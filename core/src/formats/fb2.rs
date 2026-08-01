//! FictionBook parsing.
//!
//! A single XML document. Beware encoding: a great many FB2 files in the
//! wild are windows-1251 or koi8-r and declare it only in the XML prologue.
//! `.fb2.zip` and `.fbz` are zipped single documents and arrive here too.
//!
//! See the contract in [`super`] — it is binding, not advisory.

use crate::model::{BookMeta, Chapter, Format, ParsedBook, Resource, TocEntry};
use crate::sanitize;
use crate::{Error, Result};
use base64::Engine;
use quick_xml::events::{BytesEnd, BytesStart, Event};
use quick_xml::{Reader, XmlVersion};
use std::collections::{HashMap, HashSet};
use std::io::{Cursor, Read};

const FORMAT: &str = "FictionBook";
const XML: XmlVersion = XmlVersion::Implicit1_0;

/// How deep the element tree may nest. Past this a document is generated or
/// hostile rather than typeset, and the rendering walk has to stay off the
/// stack's edge; deeper subtrees are dropped.
const MAX_DEPTH: usize = 64;

/// How deep the table of contents may nest before we stop following it.
const MAX_TOC_DEPTH: usize = 12;

/// Deepest heading a nested section can reach.
const MAX_HEADING: usize = 6;

/// Elements dropped with their contents. None of these are FictionBook; they
/// arrive when someone has pasted a web page into a book, and their text is
/// markup rather than prose. Anything else unrecognised keeps its contents.
const DROPPED: [&str; 20] = [
    "script", "style", "link", "meta", "base", "iframe", "object", "embed", "applet", "form",
    "input", "button", "select", "textarea", "noscript", "svg", "canvas", "video", "audio",
    "template",
];

/// Books in the wild wrap base64 at every width imaginable and truncate the
/// last block; nothing about a broken image should cost us the text around it.
const BASE64: base64::engine::GeneralPurpose = base64::engine::GeneralPurpose::new(
    &base64::alphabet::STANDARD,
    base64::engine::general_purpose::GeneralPurposeConfig::new()
        .with_decode_padding_mode(base64::engine::DecodePaddingMode::Indifferent)
        .with_decode_allow_trailing_bits(true),
);

/// Parse a FictionBook file into the normalised model.
///
/// `source_name` is the original filename or the last path segment of the URL;
/// use it only as a fallback title.
pub fn parse(bytes: &[u8], source_name: &str) -> Result<ParsedBook> {
    let unzipped;
    let bytes = if bytes.starts_with(b"PK\x03\x04") {
        unzipped = unzip(bytes)?;
        unzipped.as_slice()
    } else {
        bytes
    };

    let document = read_document(&decode(bytes));
    let root = document
        .root
        .element("fictionbook")
        .unwrap_or(&document.root);

    let bodies = root.elements("body");
    if bodies.is_empty() {
        return Err(Error::malformed(FORMAT, "it has no body"));
    }

    let mut names = Names::default();
    let sources = chapter_sources(&bodies, &mut names);
    if sources.is_empty() {
        return Err(Error::malformed(FORMAT, "it contains no readable text"));
    }

    let mut images = HashMap::new();
    let mut resources = Vec::new();
    for binary in &document.binaries {
        if images.contains_key(&binary.id) {
            continue;
        }
        let name = names.assign(&binary.id);
        images.insert(binary.id.clone(), name.clone());
        resources.push(Resource {
            name,
            mime: binary.mime.clone(),
            data: binary.data.clone(),
        });
    }

    let mut anchors: HashMap<String, usize> = HashMap::new();
    for (index, source) in sources.iter().enumerate() {
        for node in &source.nodes {
            register_anchors(node, index, &mut anchors);
        }
    }

    let chapter_ids: Vec<String> = sources.iter().map(|s| s.id.clone()).collect();
    let mut chapters = Vec::with_capacity(sources.len());
    for (index, source) in sources.iter().enumerate() {
        let mut renderer = Renderer {
            chapter: index,
            anchors: &anchors,
            chapter_ids: &chapter_ids,
            images: &images,
            written: HashSet::new(),
        };
        let mut html = String::new();
        for node in &source.nodes {
            renderer.node(node, 0, &mut html);
        }
        chapters.push(Chapter {
            id: source.id.clone(),
            title: source.title.clone(),
            html: sanitize::clean_fragment(&html),
        });
    }

    let toc = build_toc(&sources, &anchors);
    let mut meta = read_meta(root);
    if meta.title.trim().is_empty() {
        meta.title = super::title_from_filename(source_name);
    }
    let cover = cover_of(root, &images, &resources);

    Ok(ParsedBook {
        meta,
        format: Format::Fb2,
        chapters,
        toc,
        cover,
        resources,
    })
}

/// A `.fb2.zip` or `.fbz` holds exactly one document. Anything else is a
/// collection, and we have no way to choose from it.
fn unzip(bytes: &[u8]) -> Result<Vec<u8>> {
    let mut zip = zip::ZipArchive::new(Cursor::new(bytes))
        .map_err(|e| Error::malformed(FORMAT, format!("the archive could not be opened ({e})")))?;
    let members: Vec<String> = zip
        .file_names()
        .filter(|name| !name.ends_with('/'))
        .map(str::to_owned)
        .collect();
    let mut books: Vec<&String> = members
        .iter()
        .filter(|name| name.to_lowercase().ends_with(".fb2"))
        .collect();
    if books.is_empty() && members.len() == 1 {
        books = members.iter().collect();
    }
    let name = match books.as_slice() {
        [only] => (*only).clone(),
        [] => return Err(Error::malformed(FORMAT, "the archive holds no book")),
        _ => {
            return Err(Error::malformed(
                FORMAT,
                "the archive holds more than one book",
            ))
        }
    };
    let file = zip
        .by_name(&name)
        .map_err(|e| Error::malformed(FORMAT, format!("{name} could not be read ({e})")))?;
    let mut out = Vec::new();
    file.take(crate::MAX_BOOK_BYTES)
        .read_to_end(&mut out)
        .map_err(|e| Error::malformed(FORMAT, format!("{name} could not be read ({e})")))?;
    Ok(out)
}

// ---- document tree ---------------------------------------------------------

/// The parsed document, with the base64 payloads lifted out of the tree so a
/// book of plates does not carry its art twice.
struct Document {
    root: Element,
    binaries: Vec<Binary>,
}

struct Binary {
    id: String,
    mime: String,
    data: Vec<u8>,
}

enum Node {
    Text(String),
    Element(Element),
}

struct Element {
    name: String,
    attrs: Vec<(String, String)>,
    children: Vec<Node>,
}

impl Element {
    fn new(name: &str) -> Element {
        Element {
            name: name.to_string(),
            attrs: Vec::new(),
            children: Vec::new(),
        }
    }

    fn attr(&self, name: &str) -> Option<&str> {
        self.attrs
            .iter()
            .find(|(key, value)| key == name && !value.is_empty())
            .map(|(_, value)| value.as_str())
    }

    fn elements(&self, name: &str) -> Vec<&Element> {
        self.children
            .iter()
            .filter_map(|node| match node {
                Node::Element(e) if e.name == name => Some(e),
                _ => None,
            })
            .collect()
    }

    fn element(&self, name: &str) -> Option<&Element> {
        self.children.iter().find_map(|node| match node {
            Node::Element(e) if e.name == name => Some(e),
            _ => None,
        })
    }

    /// Text of an element and everything under it, whitespace collapsed.
    fn text(&self) -> String {
        let mut out = String::new();
        gather_text(self, &mut out);
        collapse(&out)
    }

    /// Text of a descendant, or `None` when the element is absent or empty.
    fn text_of(&self, name: &str) -> Option<String> {
        let text = self.element(name)?.text();
        (!text.is_empty()).then_some(text)
    }
}

fn gather_text(e: &Element, out: &mut String) {
    for node in &e.children {
        match node {
            Node::Text(text) => out.push_str(text),
            Node::Element(child) => {
                gather_text(child, out);
                if BLOCK.contains(&child.name.as_str()) {
                    out.push(' ');
                }
            }
        }
    }
}

/// FB2 elements that end a line of text rather than sitting inside one.
const BLOCK: [&str; 8] = [
    "p",
    "v",
    "subtitle",
    "empty-line",
    "stanza",
    "title",
    "text-author",
    "td",
];

/// Every line of prose under an element, in order, one string per line.
fn lines_of(e: &Element) -> Vec<String> {
    let mut out = Vec::new();
    for node in &e.children {
        let Node::Element(child) = node else { continue };
        match child.name.as_str() {
            "p" | "v" | "subtitle" | "text-author" => {
                let text = child.text();
                if !text.is_empty() {
                    out.push(text);
                }
            }
            "empty-line" | "image" | "binary" => {}
            _ => out.extend(lines_of(child)),
        }
    }
    out
}

fn read_document(text: &str) -> Document {
    let mut reader = xml_reader(text);
    let mut stack = vec![Element::new("document")];
    let mut binaries = Vec::new();

    loop {
        match reader.read_event() {
            Ok(Event::Start(ref e)) => {
                let name = local(e);
                if name == "binary" {
                    if let Some(binary) = read_binary(&mut reader, e) {
                        binaries.push(binary);
                    }
                } else if stack.len() >= MAX_DEPTH {
                    skip_subtree(&mut reader, &name);
                } else {
                    stack.push(Element {
                        name,
                        attrs: attributes(e),
                        children: Vec::new(),
                    });
                }
            }
            Ok(Event::Empty(ref e)) => {
                let element = Element {
                    name: local(e),
                    attrs: attributes(e),
                    children: Vec::new(),
                };
                if let Some(top) = stack.last_mut() {
                    top.children.push(Node::Element(element));
                }
            }
            // An end tag that matches nothing open is noise from a hand-edited
            // file; one that matches something deeper closes everything above
            // it, which is what a browser does with the same input.
            Ok(Event::End(ref e)) => {
                let name = local_end(e);
                if let Some(at) = stack.iter().rposition(|open| open.name == name) {
                    while stack.len() > at.max(1) {
                        close(&mut stack);
                    }
                }
            }
            Ok(Event::Text(ref t)) => {
                if let Ok(text) = t.xml_content(XML) {
                    push_text(&mut stack, &text);
                }
            }
            Ok(Event::CData(ref c)) => {
                if let Ok(text) = c.decode() {
                    push_text(&mut stack, &text);
                }
            }
            Ok(Event::GeneralRef(ref r)) => push_text(&mut stack, &reference_text(r)),
            Ok(Event::Eof) | Err(_) => break,
            _ => {}
        }
    }

    while stack.len() > 1 {
        close(&mut stack);
    }
    Document {
        root: stack.pop().unwrap_or_else(|| Element::new("document")),
        binaries,
    }
}

fn close(stack: &mut Vec<Element>) {
    if stack.len() < 2 {
        return;
    }
    if let Some(done) = stack.pop() {
        if let Some(parent) = stack.last_mut() {
            parent.children.push(Node::Element(done));
        }
    }
}

fn push_text(stack: &mut [Element], text: &str) {
    if text.is_empty() {
        return;
    }
    if let Some(top) = stack.last_mut() {
        top.children.push(Node::Text(text.to_string()));
    }
}

fn read_binary(reader: &mut Reader<&[u8]>, start: &BytesStart) -> Option<Binary> {
    let id = attr(start, "id")?;
    let declared = attr(start, "content-type").unwrap_or_default();
    let mut encoded = String::new();
    loop {
        match reader.read_event() {
            Ok(Event::Text(ref t)) => {
                if let Ok(text) = t.xml_content(XML) {
                    encoded.push_str(&text);
                }
            }
            Ok(Event::CData(ref c)) => {
                if let Ok(text) = c.decode() {
                    encoded.push_str(&text);
                }
            }
            Ok(Event::End(ref e)) if local_end(e) == "binary" => break,
            Ok(Event::Eof) | Err(_) => break,
            _ => {}
        }
    }
    let data = from_base64(&encoded)?;
    if data.is_empty() {
        return None;
    }
    let mime = match declared.trim() {
        "" => guess_mime(&id),
        declared => declared.to_lowercase(),
    };
    Some(Binary { id, mime, data })
}

fn from_base64(encoded: &str) -> Option<Vec<u8>> {
    let mut packed: String = encoded
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '/' | '='))
        .collect();
    if !packed.ends_with('=') {
        packed.truncate(packed.len() - packed.len() % 4);
    }
    BASE64.decode(packed).ok()
}

fn guess_mime(id: &str) -> String {
    match extension(id).as_str() {
        "png" => "image/png",
        "gif" => "image/gif",
        "svg" => "image/svg+xml",
        "webp" => "image/webp",
        "bmp" => "image/bmp",
        _ => "image/jpeg",
    }
    .to_string()
}

// ---- metadata --------------------------------------------------------------

fn read_meta(root: &Element) -> BookMeta {
    let description = root.element("description");
    let title_info = description.and_then(|d| d.element("title-info"));
    let publish_info = description.and_then(|d| d.element("publish-info"));
    let document_info = description.and_then(|d| d.element("document-info"));

    let mut meta = BookMeta::default();
    if let Some(info) = title_info {
        meta.title = info.text_of("book-title").unwrap_or_default();
        meta.authors = info
            .elements("author")
            .into_iter()
            .filter_map(author_name)
            .collect();
        meta.language = info.text_of("lang");
        meta.description = info.element("annotation").and_then(annotation_text);
        meta.published = info.element("date").and_then(date_value);
    }
    if meta.title.is_empty() {
        meta.title = publish_info
            .and_then(|info| info.text_of("book-name"))
            .unwrap_or_default();
    }
    meta.publisher = publish_info.and_then(|info| info.text_of("publisher"));
    if meta.published.is_none() {
        meta.published = publish_info.and_then(|info| info.text_of("year"));
    }
    meta.identifier = document_info.and_then(|info| info.text_of("id"));
    meta
}

/// First, middle and last name in that order. A person with only a nickname —
/// common on the Russian sites these files come from — is named by it.
fn author_name(author: &Element) -> Option<String> {
    let parts: Vec<String> = ["first-name", "middle-name", "last-name"]
        .iter()
        .filter_map(|part| author.text_of(part))
        .collect();
    let name = parts.join(" ");
    let name = if name.is_empty() {
        author.text_of("nickname")?
    } else {
        name
    };
    let name = name.trim().to_string();
    (!name.is_empty()).then_some(name)
}

fn annotation_text(annotation: &Element) -> Option<String> {
    let text = lines_of(annotation).join("\n\n");
    (!text.is_empty()).then_some(text)
}

/// `<date>` carries a machine-readable `value` and a printed form; prefer the
/// one that sorts.
fn date_value(date: &Element) -> Option<String> {
    let value = date
        .attr("value")
        .map(str::to_string)
        .unwrap_or_else(|| date.text());
    let value = value.trim().to_string();
    (!value.is_empty()).then_some(value)
}

fn cover_of(
    root: &Element,
    images: &HashMap<String, String>,
    resources: &[Resource],
) -> Option<Resource> {
    let name = root
        .element("description")
        .and_then(|d| d.element("title-info"))
        .and_then(|info| info.element("coverpage"))
        .and_then(|page| page.element("image"))
        .and_then(image_target)
        .and_then(|id| images.get(&id))
        .or_else(|| {
            images
                .iter()
                .find(|(id, _)| id.to_lowercase().contains("cover"))
                .map(|(_, name)| name)
        })?;
    resources
        .iter()
        .find(|resource| &resource.name == name && resource.is_image())
        .cloned()
}

/// The binary an `<image>` points at. The reference is an `xlink:href` under
/// whatever prefix the file chose, so it is matched on its local name.
fn image_target(image: &Element) -> Option<String> {
    let href = image.attr("href")?.trim();
    let id = href.strip_prefix('#').unwrap_or(href);
    (!id.is_empty()).then(|| id.to_string())
}

// ---- chapters --------------------------------------------------------------

/// One chapter before it is rendered: the nodes it covers and the identity it
/// will be addressed by.
struct ChapterSource<'a> {
    id: String,
    title: Option<String>,
    nodes: Vec<&'a Node>,
}

/// Split the bodies into chapters.
///
/// The first body is the book: each top-level `<section>` is a chapter, and
/// anything standing in front of the first section — an epigraph, a dedication
/// — becomes the front matter. Later bodies are footnote apparatus and stay
/// whole, so a book with four hundred notes does not become four hundred
/// chapters.
fn chapter_sources<'a>(bodies: &[&'a Element], names: &mut Names) -> Vec<ChapterSource<'a>> {
    let mut sources: Vec<ChapterSource<'a>> = Vec::new();
    for (index, body) in bodies.iter().enumerate() {
        let body_title = body.element("title").map(|title| lines_of(title).join(" "));
        let body_title = body_title.filter(|text| !text.is_empty());

        if index > 0 {
            let nodes: Vec<&Node> = body.children.iter().collect();
            if !nodes.is_empty() {
                sources.push(ChapterSource {
                    id: names.assign(body.attr("id").unwrap_or("notes")),
                    title: body_title,
                    nodes,
                });
            }
            continue;
        }

        let mut front: Vec<&Node> = Vec::new();
        for node in &body.children {
            match node {
                Node::Element(e) if e.name == "section" => {
                    if !front.is_empty() {
                        sources.push(ChapterSource {
                            id: names.assign("front-matter"),
                            title: body_title.clone(),
                            nodes: std::mem::take(&mut front),
                        });
                    }
                    let title = lines_of_title(e);
                    sources.push(ChapterSource {
                        id: names.assign(e.attr("id").unwrap_or("section")),
                        title,
                        nodes: vec![node],
                    });
                }
                // The body title names the book, which the metadata already
                // carries; it is not front matter on its own.
                Node::Element(e) if e.name == "title" && sources.is_empty() => {}
                Node::Text(text) if text.trim().is_empty() => {}
                other => match sources.last_mut() {
                    Some(last) => last.nodes.push(other),
                    None => front.push(other),
                },
            }
        }
        if !front.is_empty() {
            sources.push(ChapterSource {
                id: names.assign("front-matter"),
                title: body_title,
                nodes: front,
            });
        }
    }
    sources
}

fn lines_of_title(section: &Element) -> Option<String> {
    let title = section.element("title")?;
    let text = lines_of(title).join(" ");
    (!text.is_empty()).then_some(text)
}

/// Record which chapter each `id` lives in, so a reference can be told from a
/// dangling one and pointed at the right chapter.
fn register_anchors(node: &Node, chapter: usize, anchors: &mut HashMap<String, usize>) {
    let Node::Element(e) = node else { return };
    if let Some(id) = e.attr("id") {
        anchors.entry(id.to_string()).or_insert(chapter);
    }
    for child in &e.children {
        register_anchors(child, chapter, anchors);
    }
}

#[derive(Default)]
struct Names {
    used: HashSet<String>,
}

impl Names {
    fn assign(&mut self, hint: &str) -> String {
        let base = slug(hint);
        let mut candidate = base.clone();
        let mut n = 2;
        while !self.used.insert(candidate.clone()) {
            candidate = format!("{n}-{base}");
            n += 1;
        }
        candidate
    }
}

fn slug(name: &str) -> String {
    let mut out = String::with_capacity(name.len());
    for ch in name.chars() {
        if ch.is_ascii_alphanumeric() || matches!(ch, '.' | '-' | '_') {
            out.push(ch);
        } else if !out.ends_with('-') {
            out.push('-');
        }
    }
    let trimmed = out.trim_matches(|c| c == '-' || c == '.');
    if trimmed.is_empty() {
        "part".to_string()
    } else {
        trimmed.to_string()
    }
}

fn extension(name: &str) -> String {
    name.rsplit_once('.')
        .map(|(_, ext)| ext.to_lowercase())
        .unwrap_or_default()
}

// ---- table of contents -----------------------------------------------------

fn build_toc(sources: &[ChapterSource], anchors: &HashMap<String, usize>) -> Vec<TocEntry> {
    let mut toc = Vec::new();
    for (index, source) in sources.iter().enumerate() {
        // A chapter that is one titled section is that section's entry; the
        // section's own id would only point the reader back at the top of the
        // page they are already on.
        let single = match source.nodes.as_slice() {
            [Node::Element(e)] if e.name == "section" => Some(e),
            _ => None,
        };
        let children = match single {
            Some(section) => section_entries(&section.children, index, anchors, 1),
            None => {
                let mut entries = Vec::new();
                for node in &source.nodes {
                    entries.extend(entries_of(node, index, anchors, 1));
                }
                entries
            }
        };
        match &source.title {
            Some(title) => toc.push(TocEntry {
                title: title.clone(),
                chapter: index,
                anchor: None,
                children,
            }),
            None => toc.extend(children),
        }
    }
    toc
}

fn section_entries(
    nodes: &[Node],
    chapter: usize,
    anchors: &HashMap<String, usize>,
    depth: usize,
) -> Vec<TocEntry> {
    let mut out = Vec::new();
    for node in nodes {
        out.extend(entries_of(node, chapter, anchors, depth));
    }
    out
}

fn entries_of(
    node: &Node,
    chapter: usize,
    anchors: &HashMap<String, usize>,
    depth: usize,
) -> Vec<TocEntry> {
    if depth > MAX_TOC_DEPTH {
        return Vec::new();
    }
    let Node::Element(e) = node else {
        return Vec::new();
    };
    if e.name != "section" {
        return Vec::new();
    }
    let children = section_entries(&e.children, chapter, anchors, depth + 1);
    let Some(title) = lines_of_title(e) else {
        return children;
    };
    let anchor = e
        .attr("id")
        .filter(|id| anchors.get(*id) == Some(&chapter))
        .map(str::to_string);
    vec![TocEntry {
        title,
        chapter,
        anchor,
        children,
    }]
}

// ---- chapter html ----------------------------------------------------------

struct Renderer<'a> {
    chapter: usize,
    anchors: &'a HashMap<String, usize>,
    chapter_ids: &'a [String],
    images: &'a HashMap<String, String>,
    /// Ids already written into this chapter. A book that repeats an id would
    /// otherwise give the reading view two targets with the same name.
    written: HashSet<String>,
}

impl Renderer<'_> {
    fn node(&mut self, node: &Node, depth: usize, out: &mut String) {
        match node {
            Node::Text(text) => escape_into(text, out),
            Node::Element(e) => self.element(e, depth, out),
        }
    }

    fn children(&mut self, e: &Element, depth: usize, out: &mut String) {
        for child in &e.children {
            self.node(child, depth, out);
        }
    }

    fn element(&mut self, e: &Element, depth: usize, out: &mut String) {
        match e.name.as_str() {
            "section" => self.section(e, depth, out),
            "title" => self.heading(e, heading_level(depth), None, out),
            "subtitle" => self.heading(e, 3, e.attr("id"), out),
            "p" => self.wrap(e, "p", depth, out),
            "cite" | "epigraph" | "poem" => self.wrap(e, "blockquote", depth, out),
            "stanza" => self.stanza(e, depth, out),
            "v" => self.wrap(e, "p", depth, out),
            "emphasis" => self.wrap(e, "em", depth, out),
            "strong" => self.wrap(e, "strong", depth, out),
            "strikethrough" => self.wrap(e, "s", depth, out),
            "code" => self.wrap(e, "code", depth, out),
            "sub" => self.wrap(e, "sub", depth, out),
            "sup" => self.wrap(e, "sup", depth, out),
            "style" => self.wrap(e, "span", depth, out),
            "table" => self.wrap(e, "table", depth, out),
            "tr" => self.wrap(e, "tr", depth, out),
            "td" => self.cell(e, "td", depth, out),
            "th" => self.cell(e, "th", depth, out),
            "text-author" => {
                out.push_str("<p><cite>");
                self.children(e, depth, out);
                out.push_str("</cite></p>");
            }
            "empty-line" => out.push_str("<br />"),
            "image" => self.image(e, out),
            "a" => self.anchor(e, depth, out),
            "binary" | "description" => {}
            name if DROPPED.contains(&name) => {}
            _ => self.children(e, depth, out),
        }
    }

    /// A section's id belongs on its heading, which is where a reader arriving
    /// from the contents should land. Only an untitled section keeps it on the
    /// wrapper.
    fn section(&mut self, e: &Element, depth: usize, out: &mut String) {
        let mut head = String::new();
        if let Some(title) = e.element("title") {
            self.heading(title, heading_level(depth), e.attr("id"), &mut head);
        }
        out.push_str("<section");
        if head.is_empty() {
            self.push_id(e, out);
        }
        out.push('>');
        out.push_str(&head);

        let mut titled = false;
        for child in &e.children {
            if let Node::Element(element) = child {
                if !titled && element.name == "title" {
                    titled = true;
                    continue;
                }
            }
            self.node(child, depth + 1, out);
        }
        out.push_str("</section>");
    }

    /// An FB2 title holds paragraphs; a heading cannot. The lines are joined
    /// with breaks so a two-line chapter title still reads as two lines.
    fn heading(&mut self, title: &Element, level: usize, id: Option<&str>, out: &mut String) {
        let mut inner = String::new();
        for child in &title.children {
            match child {
                Node::Element(e) if e.name == "p" || e.name == "v" => {
                    if !inner.is_empty() {
                        inner.push_str("<br />");
                    }
                    self.children(e, level, &mut inner);
                }
                Node::Element(e) if e.name == "empty-line" => {}
                other => self.node(other, level, &mut inner),
            }
        }
        if collapse(&strip_tags(&inner)).is_empty() {
            return;
        }
        out.push_str(&format!("<h{level}"));
        // The section carries the id, but its heading is where a reader
        // arriving from the contents should land.
        if let Some(id) = id {
            self.push_named_id(id, out);
        }
        out.push('>');
        out.push_str(&inner);
        out.push_str(&format!("</h{level}>"));
    }

    fn stanza(&mut self, e: &Element, depth: usize, out: &mut String) {
        let mut verses = String::new();
        for child in &e.children {
            let Node::Element(element) = child else {
                continue;
            };
            match element.name.as_str() {
                "v" => {
                    if !verses.is_empty() {
                        verses.push_str("<br />");
                    }
                    self.children(element, depth, &mut verses);
                }
                _ => self.element(element, depth, out),
            }
        }
        if !verses.is_empty() {
            out.push_str("<p>");
            out.push_str(&verses);
            out.push_str("</p>");
        }
    }

    fn wrap(&mut self, e: &Element, tag: &str, depth: usize, out: &mut String) {
        out.push('<');
        out.push_str(tag);
        self.push_id(e, out);
        out.push('>');
        self.children(e, depth, out);
        out.push_str(&format!("</{tag}>"));
    }

    fn cell(&mut self, e: &Element, tag: &str, depth: usize, out: &mut String) {
        out.push('<');
        out.push_str(tag);
        self.push_id(e, out);
        for span in ["colspan", "rowspan"] {
            if let Some(value) = e.attr(span) {
                if value.chars().all(|c| c.is_ascii_digit()) {
                    out.push_str(&format!(" {span}=\"{value}\""));
                }
            }
        }
        out.push('>');
        self.children(e, depth, out);
        out.push_str(&format!("</{tag}>"));
    }

    fn image(&mut self, e: &Element, out: &mut String) {
        let Some(name) = image_target(e).and_then(|id| self.images.get(&id)) else {
            return;
        };
        out.push_str(&format!("<img src=\"res:{}\"", escape(name)));
        if let Some(alt) = e.attr("alt").or_else(|| e.attr("title")) {
            out.push_str(&format!(" alt=\"{}\"", escape(alt)));
        }
        out.push_str(" />");
    }

    /// FB2 links are internal or they are the web, and the web does not belong
    /// in a chapter. An unresolvable link keeps its text and loses its tag.
    fn anchor(&mut self, e: &Element, depth: usize, out: &mut String) {
        match e.attr("href").and_then(|href| self.href(href)) {
            Some(href) => {
                out.push_str(&format!("<a href=\"{}\">", escape(&href)));
                self.children(e, depth, out);
                out.push_str("</a>");
            }
            None => self.children(e, depth, out),
        }
    }

    fn href(&self, raw: &str) -> Option<String> {
        let target = raw.trim().strip_prefix('#')?;
        if target.is_empty() {
            return None;
        }
        match self.anchors.get(target) {
            Some(chapter) if *chapter == self.chapter => Some(format!("#{target}")),
            Some(chapter) => {
                let id = self.chapter_ids.get(*chapter)?;
                Some(format!("res:{id}#{target}"))
            }
            None => self.images.get(target).map(|name| format!("res:{name}")),
        }
    }

    fn push_id(&mut self, e: &Element, out: &mut String) {
        if let Some(id) = e.attr("id") {
            self.push_named_id(id, out);
        }
    }

    fn push_named_id(&mut self, id: &str, out: &mut String) {
        if self.anchors.get(id) != Some(&self.chapter) {
            return;
        }
        if !self.written.insert(id.to_string()) {
            return;
        }
        out.push_str(&format!(" id=\"{}\"", escape(id)));
    }
}

fn heading_level(depth: usize) -> usize {
    (2 + depth).min(MAX_HEADING)
}

fn escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    escape_into(text, &mut out);
    out.replace('"', "&quot;")
}

fn escape_into(text: &str, out: &mut String) {
    for ch in text.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            _ => out.push(ch),
        }
    }
}

fn strip_tags(html: &str) -> String {
    let mut out = String::with_capacity(html.len());
    let mut in_tag = false;
    for ch in html.chars() {
        match ch {
            '<' => in_tag = true,
            '>' => {
                in_tag = false;
                out.push(' ');
            }
            _ if !in_tag => out.push(ch),
            _ => {}
        }
    }
    out
}

fn collapse(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

// ---- xml and text ----------------------------------------------------------

fn xml_reader(text: &str) -> Reader<&[u8]> {
    let mut reader = Reader::from_reader(text.as_bytes());
    let config = reader.config_mut();
    config.check_end_names = false;
    config.allow_unmatched_ends = true;
    config.allow_dangling_amp = true;
    reader
}

fn skip_subtree(reader: &mut Reader<&[u8]>, name: &str) {
    let mut level = 1usize;
    loop {
        match reader.read_event() {
            Ok(Event::Start(ref e)) if local(e) == name => level += 1,
            Ok(Event::End(ref e)) if local_end(e) == name => {
                level -= 1;
                if level == 0 {
                    break;
                }
            }
            Ok(Event::Eof) | Err(_) => break,
            _ => {}
        }
    }
}

fn local(e: &BytesStart) -> String {
    String::from_utf8_lossy(e.local_name().as_ref()).to_lowercase()
}

fn local_end(e: &BytesEnd) -> String {
    String::from_utf8_lossy(e.local_name().as_ref()).to_lowercase()
}

fn attr(e: &BytesStart, name: &str) -> Option<String> {
    attributes(e)
        .into_iter()
        .find(|(key, value)| key == name && !value.is_empty())
        .map(|(_, value)| value)
}

fn attributes(e: &BytesStart) -> Vec<(String, String)> {
    e.attributes()
        .flatten()
        .filter_map(|attribute| {
            let key = String::from_utf8_lossy(attribute.key.local_name().as_ref()).to_lowercase();
            let value = attribute.normalized_value(XML).ok()?.into_owned();
            Some((key, value))
        })
        .collect()
}

fn reference_text(r: &quick_xml::events::BytesRef) -> String {
    if let Ok(Some(ch)) = r.resolve_char_ref() {
        return ch.to_string();
    }
    match r.decode().ok().as_deref() {
        Some("amp") => "&".to_string(),
        Some("lt") => "<".to_string(),
        Some("gt") => ">".to_string(),
        Some("quot") => "\"".to_string(),
        Some("apos") => "'".to_string(),
        Some("nbsp") => "\u{a0}".to_string(),
        _ => String::new(),
    }
}

/// Decode a document, believing the prologue only as far as it is believable.
///
/// The declaration is the best evidence there is — windows-1251 and koi8-r
/// files are otherwise indistinguishable from each other — but it is written
/// by whichever tool last touched the file, and converters routinely rewrite
/// the bytes to UTF-8 while leaving the old declaration in place.
fn decode(bytes: &[u8]) -> String {
    if let Some((encoding, bom)) = encoding_rs::Encoding::for_bom(bytes) {
        return encoding
            .decode_without_bom_handling(&bytes[bom..])
            .0
            .into_owned();
    }
    match declared_encoding(bytes) {
        Some(encoding) => {
            if encoding != encoding_rs::UTF_8 && is_wide_utf8(bytes) {
                return String::from_utf8_lossy(bytes).into_owned();
            }
            let (text, malformed) = encoding.decode_without_bom_handling(bytes);
            if !malformed {
                return text.into_owned();
            }
        }
        None => {
            if let Ok(text) = std::str::from_utf8(bytes) {
                return text.to_string();
            }
        }
    }
    sniff(bytes)
}

/// Whether the bytes are UTF-8 and actually use it. Legacy Cyrillic text is
/// almost never valid UTF-8, so this settles a wrong declaration; text that is
/// pure ASCII proves nothing either way and is left to the declaration.
fn is_wide_utf8(bytes: &[u8]) -> bool {
    std::str::from_utf8(bytes).is_ok() && bytes.iter().any(|b| *b >= 0x80)
}

fn sniff(bytes: &[u8]) -> String {
    let mut detector = chardetng::EncodingDetector::new(chardetng::Iso2022JpDetection::Deny);
    detector.feed(bytes, true);
    detector
        .guess(None, chardetng::Utf8Detection::Allow)
        .decode_without_bom_handling(bytes)
        .0
        .into_owned()
}

/// The `encoding` pseudo-attribute of the XML declaration. Read from raw bytes
/// because the encoding is what we are trying to learn; the declaration itself
/// is ASCII in every encoding a book uses.
fn declared_encoding(bytes: &[u8]) -> Option<&'static encoding_rs::Encoding> {
    let head = &bytes[..bytes.len().min(1024)];
    let head: String = head
        .iter()
        .map(|b| if b.is_ascii() { *b as char } else { ' ' })
        .collect();
    let head = head.to_lowercase();
    let declaration = head.find("<?xml").map(|at| &head[at..])?;
    let declaration = &declaration[..declaration.find("?>").unwrap_or(declaration.len())];
    let at = declaration.find("encoding")?;
    let rest = declaration[at + "encoding".len()..].trim_start();
    let rest = rest.strip_prefix('=')?.trim_start_matches(['"', '\'', ' ']);
    let label: String = rest
        .chars()
        .take_while(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.' | ':'))
        .collect();
    encoding_rs::Encoding::for_label(label.as_bytes())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::text_length;
    use crate::sanitize::text_of;
    use std::io::Write;

    /// A whole document around `description` and `body` fragments.
    fn book(description: &str, body: &str) -> String {
        format!(
            r#"<?xml version="1.0" encoding="utf-8"?>
<FictionBook xmlns="http://www.gribuser.ru/xml/fictionbook/2.0"
             xmlns:l="http://www.w3.org/1999/xlink">
  <description>{description}</description>
  {body}
</FictionBook>"#
        )
    }

    fn titled(title: &str) -> String {
        format!("<title-info><book-title>{title}</book-title></title-info>")
    }

    /// A one-pixel PNG, so the binary in a fixture is a real image.
    const PIXEL: &[u8] = &[
        0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A, 0x00, 0x00, 0x00, 0x0D, 0x49, 0x48, 0x44,
        0x52, 0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x08, 0x06, 0x00, 0x00, 0x00, 0x1F,
        0x15, 0xC4, 0x89,
    ];

    fn pixel_base64() -> String {
        BASE64.encode(PIXEL)
    }

    fn zip_of(members: &[(&str, &[u8])]) -> Vec<u8> {
        let options = zip::write::SimpleFileOptions::default();
        let mut writer = zip::ZipWriter::new(Cursor::new(Vec::new()));
        for (name, data) in members {
            writer.start_file(*name, options).expect("zip entry");
            writer.write_all(data).expect("zip write");
        }
        writer.finish().expect("zip finish").into_inner()
    }

    #[test]
    fn a_book_carries_its_description() {
        let description = r#"<title-info>
            <author><first-name>Лев</first-name><middle-name>Николаевич</middle-name>
                    <last-name>Толстой</last-name></author>
            <book-title>Война и мир</book-title>
            <annotation><p>Роман-эпопея.</p><p>Четыре тома.</p></annotation>
            <date value="1869-01-01">1869</date>
            <lang>ru</lang>
          </title-info>
          <document-info><id>fb2-0001</id></document-info>
          <publish-info><publisher>Русский вестник</publisher><year>1869</year></publish-info>"#;
        let source = book(
            description,
            "<body><section><title><p>Том первый</p></title>\
             <p>Всё смешалось в доме Облонских, и это надолго.</p></section></body>",
        );

        let parsed = parse(source.as_bytes(), "voyna.fb2").expect("the book parses");
        assert_eq!(parsed.meta.title, "Война и мир");
        assert_eq!(parsed.meta.authors, vec!["Лев Николаевич Толстой"]);
        assert_eq!(parsed.meta.language.as_deref(), Some("ru"));
        assert_eq!(parsed.meta.publisher.as_deref(), Some("Русский вестник"));
        assert_eq!(parsed.meta.published.as_deref(), Some("1869-01-01"));
        assert_eq!(parsed.meta.identifier.as_deref(), Some("fb2-0001"));
        assert_eq!(
            parsed.meta.description.as_deref(),
            Some("Роман-эпопея.\n\nЧетыре тома.")
        );
        assert_eq!(parsed.format, Format::Fb2);
        assert_eq!(parsed.chapters.len(), 1);
        assert_eq!(parsed.chapters[0].title.as_deref(), Some("Том первый"));
    }

    #[test]
    fn an_author_with_only_a_nickname_keeps_it() {
        let description = "<title-info><book-title>Записки</book-title>\
             <author><nickname>Аноним</nickname></author>\
             <author><first-name>  Иван  </first-name><last-name>Петров</last-name></author>\
             </title-info>";
        let source = book(
            description,
            "<body><section><p>Текст, который достаточно длинный.</p></section></body>",
        );
        let parsed = parse(source.as_bytes(), "x.fb2").expect("the book parses");
        assert_eq!(parsed.meta.authors, vec!["Аноним", "Иван Петров"]);
    }

    #[test]
    fn windows_1251_text_round_trips() {
        let source = format!(
            r#"<?xml version="1.0" encoding="windows-1251"?>
<FictionBook xmlns:l="http://www.w3.org/1999/xlink">
  <description><title-info><book-title>Преступление и наказание</book-title>
    <lang>ru</lang></title-info></description>
  <body><section><title><p>Часть первая</p></title>
    <p>В начале июля, в чрезвычайно жаркое время, под вечер.</p>
    <p>Он <emphasis>сказал</emphasis>: «да».</p>
  </section></body>
</FictionBook>"#
        );
        let (bytes, _, unmappable) = encoding_rs::WINDOWS_1251.encode(&source);
        assert!(!unmappable, "the fixture must survive the encoding");
        assert!(bytes.contains(&0xCF), "the fixture must be single-byte");

        let parsed = parse(&bytes, "prestuplenie.fb2").expect("the book parses");
        assert_eq!(parsed.meta.title, "Преступление и наказание");
        assert_eq!(parsed.chapters[0].title.as_deref(), Some("Часть первая"));
        let text = text_of(&parsed.chapters[0].html);
        assert!(
            text.contains("В начале июля, в чрезвычайно жаркое время"),
            "text reads: {text}"
        );
        assert!(text.contains("Он сказал: «да»."), "text reads: {text}");
        assert!(!text.contains('\u{FFFD}'));
    }

    #[test]
    fn koi8_r_text_round_trips() {
        let source = r#"<?xml version="1.0" encoding="koi8-r"?>
<FictionBook><description><title-info><book-title>Мёртвые души</book-title>
 </title-info></description>
 <body><section><p>Чичиков ехал долго и приехал наконец в город NN.</p></section></body>
</FictionBook>"#;
        let (bytes, _, unmappable) = encoding_rs::KOI8_R.encode(source);
        assert!(!unmappable);

        let parsed = parse(&bytes, "dushi.fb2").expect("the book parses");
        assert_eq!(parsed.meta.title, "Мёртвые души");
        assert!(text_of(&parsed.chapters[0].html).contains("Чичиков ехал долго"));
    }

    /// Converters rewrite the bytes and forget the prologue constantly.
    #[test]
    fn a_stale_declaration_loses_to_the_actual_bytes() {
        let source = r#"<?xml version="1.0" encoding="windows-1251"?>
<FictionBook><description><title-info><book-title>Пелагия</book-title>
 </title-info></description>
 <body><section><p>Это на самом деле UTF-8, что бы ни говорил пролог.</p></section></body>
</FictionBook>"#;
        let parsed = parse(source.as_bytes(), "pelagia.fb2").expect("the book parses");
        assert_eq!(parsed.meta.title, "Пелагия");
        assert!(text_of(&parsed.chapters[0].html).contains("Это на самом деле UTF-8"));
    }

    #[test]
    fn an_undeclared_legacy_encoding_is_sniffed() {
        let prose = "Дорога шла лесом, и лес был тёмен и тих. ".repeat(12);
        let source = format!(
            "<FictionBook><description><title-info><book-title>Дорога</book-title>\
             </title-info></description><body><section><p>{prose}</p></section></body>\
             </FictionBook>"
        );
        let (bytes, _, _) = encoding_rs::WINDOWS_1251.encode(&source);
        let parsed = parse(&bytes, "doroga.fb2").expect("the book parses");
        assert!(text_of(&parsed.chapters[0].html).contains("Дорога шла лесом"));
    }

    #[test]
    fn a_utf8_bom_is_not_read_as_text() {
        let source = book(
            &titled("С меткой"),
            "<body><section><p>Первая строка книги, довольно длинная.</p></section></body>",
        );
        let mut bytes = vec![0xEF, 0xBB, 0xBF];
        bytes.extend_from_slice(source.as_bytes());
        let parsed = parse(&bytes, "bom.fb2").expect("the book parses");
        assert_eq!(parsed.meta.title, "С меткой");
        assert!(!parsed.chapters[0].html.contains('\u{FEFF}'));
    }

    #[test]
    fn top_level_sections_become_chapters() {
        let source = book(
            &titled("Сборник"),
            "<body><title><p>Сборник</p></title>\
             <section id=\"one\"><title><p>Рассказ первый</p></title><p>Раз.</p></section>\
             <section id=\"two\"><title><p>Рассказ второй</p></title><p>Два.</p></section></body>",
        );
        let parsed = parse(source.as_bytes(), "sbornik.fb2").expect("the book parses");
        assert_eq!(parsed.chapters.len(), 2);
        assert_eq!(parsed.chapters[0].id, "one");
        assert_eq!(parsed.chapters[1].id, "two");
        assert_eq!(parsed.chapters[0].title.as_deref(), Some("Рассказ первый"));
        assert_eq!(parsed.toc.len(), 2);
        assert_eq!(parsed.toc[1].title, "Рассказ второй");
        assert_eq!(parsed.toc[1].chapter, 1);
        assert!(parsed.toc[1].anchor.is_none());
    }

    #[test]
    fn nested_sections_mirror_into_the_contents() {
        let source = book(
            &titled("Роман"),
            "<body><section id=\"part1\"><title><p>Часть первая</p></title>\
               <p>Начало.</p>\
               <section id=\"ch1\"><title><p>Глава первая</p></title><p>Раз.</p>\
                 <section id=\"s1\"><title><p>Сцена</p></title><p>Три.</p></section>\
               </section>\
               <section id=\"ch2\"><title><p>Глава вторая</p></title><p>Два.</p></section>\
             </section></body>",
        );
        let parsed = parse(source.as_bytes(), "roman.fb2").expect("the book parses");
        assert_eq!(parsed.chapters.len(), 1);

        assert_eq!(parsed.toc.len(), 1);
        let part = &parsed.toc[0];
        assert_eq!(part.title, "Часть первая");
        assert_eq!(part.children.len(), 2);
        assert_eq!(part.children[0].title, "Глава первая");
        assert_eq!(part.children[0].chapter, 0);
        assert_eq!(part.children[0].anchor.as_deref(), Some("ch1"));
        assert_eq!(part.children[0].children[0].title, "Сцена");
        assert_eq!(part.children[1].anchor.as_deref(), Some("ch2"));

        let html = &parsed.chapters[0].html;
        assert!(
            html.contains("<h2 id=\"part1\">Часть первая</h2>"),
            "{html}"
        );
        assert!(html.contains("<h3 id=\"ch1\">Глава первая</h3>"), "{html}");
        assert!(html.contains("<h4 id=\"s1\">Сцена</h4>"), "{html}");
    }

    #[test]
    fn an_untitled_section_is_still_a_chapter() {
        let source = book(
            &titled("Без заголовков"),
            "<body><section><p>Первый кусок текста, вполне читаемый.</p></section>\
             <section><p>Второй кусок текста, тоже читаемый.</p></section></body>",
        );
        let parsed = parse(source.as_bytes(), "bez.fb2").expect("the book parses");
        assert_eq!(parsed.chapters.len(), 2);
        assert!(parsed.chapters[0].title.is_none());
        assert!(parsed.toc.is_empty());
    }

    #[test]
    fn front_matter_before_the_first_section_is_kept() {
        let source = book(
            &titled("Посвящение"),
            "<body><title><p>Посвящение</p></title>\
             <epigraph><p>Памяти отца.</p></epigraph>\
             <section><title><p>Глава</p></title><p>Текст главы.</p></section></body>",
        );
        let parsed = parse(source.as_bytes(), "posv.fb2").expect("the book parses");
        assert_eq!(parsed.chapters.len(), 2);
        assert_eq!(parsed.chapters[0].title.as_deref(), Some("Посвящение"));
        assert!(parsed.chapters[0].html.contains("<blockquote>"));
        assert!(text_of(&parsed.chapters[0].html).contains("Памяти отца."));
    }

    #[test]
    fn a_body_of_notes_stays_one_chapter() {
        let source = book(
            &titled("С примечаниями"),
            "<body><section id=\"main\"><title><p>Глава</p></title>\
               <p>Слово<a l:href=\"#n1\" type=\"note\">1</a> в тексте.</p></section></body>\
             <body name=\"notes\"><title><p>Примечания</p></title>\
               <section id=\"n1\"><title><p>1</p></title><p>Первое примечание.</p></section>\
               <section id=\"n2\"><title><p>2</p></title><p>Второе примечание.</p></section>\
             </body>",
        );
        let parsed = parse(source.as_bytes(), "notes.fb2").expect("the book parses");
        assert_eq!(parsed.chapters.len(), 2);
        assert_eq!(parsed.chapters[1].title.as_deref(), Some("Примечания"));

        let notes_id = &parsed.chapters[1].id;
        assert!(
            parsed.chapters[0]
                .html
                .contains(&format!("href=\"res:{notes_id}#n1\"")),
            "chapter reads: {}",
            parsed.chapters[0].html
        );
        assert!(parsed.chapters[1].html.contains("id=\"n2\""));
    }

    #[test]
    fn a_link_within_a_chapter_stays_a_fragment() {
        let source = book(
            &titled("Ссылки"),
            "<body><section id=\"one\"><p>См. <a l:href=\"#here\">ниже</a>.</p>\
             <section id=\"here\"><title><p>Ниже</p></title><p>Вот здесь.</p></section>\
             </section></body>",
        );
        let parsed = parse(source.as_bytes(), "links.fb2").expect("the book parses");
        assert!(parsed.chapters[0].html.contains("href=\"#here\""));
    }

    #[test]
    fn the_web_does_not_reach_a_chapter() {
        let source = book(
            &titled("Внешние"),
            "<body><section><p>Смотри <a l:href=\"https://example.org/x\">сайт</a> \
             и <a l:href=\"#nowhere\">пустоту</a>.</p></section></body>",
        );
        let parsed = parse(source.as_bytes(), "ext.fb2").expect("the book parses");
        let html = &parsed.chapters[0].html;
        assert!(!html.contains("http"), "{html}");
        assert!(!html.contains("<a"), "{html}");
        assert!(text_of(html).contains("Смотри сайт и пустоту."));
    }

    #[test]
    fn inline_markup_maps_onto_html() {
        let source = book(
            &titled("Разметка"),
            "<body><section>\
               <subtitle><p>Подзаголовок</p></subtitle>\
               <p><emphasis>тихо</emphasis> и <strong>громко</strong>, \
                  <strikethrough>вычеркнуто</strikethrough>, x<sup>2</sup></p>\
               <cite><p>Цитата.</p><text-author>Автор</text-author></cite>\
               <p>Раз</p><empty-line/><p>Два</p>\
             </section></body>",
        );
        let parsed = parse(source.as_bytes(), "razmetka.fb2").expect("the book parses");
        let html = &parsed.chapters[0].html;
        for fragment in [
            "<h3>Подзаголовок</h3>",
            "<em>тихо</em>",
            "<strong>громко</strong>",
            "<s>вычеркнуто</s>",
            "<sup>2</sup>",
            "<blockquote>",
            "<cite>Автор</cite>",
            "<br>",
        ] {
            assert!(html.contains(fragment), "{fragment} missing from {html}");
        }
    }

    #[test]
    fn a_poem_becomes_a_blockquote_of_lines() {
        let source = book(
            &titled("Стихи"),
            "<body><section><poem><title><p>Зимнее утро</p></title>\
               <stanza><v>Мороз и солнце; день чудесный!</v>\
                       <v>Ещё ты дремлешь, друг прелестный —</v></stanza>\
               <stanza><v>Пора, красавица, проснись:</v></stanza>\
               <text-author>Пушкин</text-author>\
             </poem></section></body>",
        );
        let parsed = parse(source.as_bytes(), "stihi.fb2").expect("the book parses");
        let html = &parsed.chapters[0].html;
        assert!(html.contains("<blockquote>"), "{html}");
        assert!(
            html.contains("Мороз и солнце; день чудесный!<br>Ещё ты дремлешь"),
            "{html}"
        );
        assert!(
            html.contains("<p>Пора, красавица, проснись:</p>"),
            "each stanza is one paragraph: {html}"
        );
        let text = text_of(html);
        assert!(text.contains("Пора, красавица, проснись:"));
        assert!(text.contains("Пушкин"));
    }

    #[test]
    fn binaries_become_resources_and_images_point_at_them() {
        let base64 = pixel_base64();
        let source = book(
            &titled("С картинкой"),
            &format!(
                "<body><section><p>До картинки.</p><image l:href=\"#plate.png\" alt=\"Гравюра\"/>\
                 <p>После картинки.</p></section></body>\
                 <binary id=\"plate.png\" content-type=\"image/png\">{base64}</binary>"
            ),
        );
        let parsed = parse(source.as_bytes(), "kartinka.fb2").expect("the book parses");
        assert_eq!(parsed.resources.len(), 1);
        assert_eq!(parsed.resources[0].name, "plate.png");
        assert_eq!(parsed.resources[0].mime, "image/png");
        assert_eq!(parsed.resources[0].data, PIXEL);
        assert!(parsed.chapters[0]
            .html
            .contains("<img src=\"res:plate.png\" alt=\"Гравюра\">"));
    }

    #[test]
    fn a_missing_binary_leaves_no_broken_image() {
        let source = book(
            &titled("Без картинки"),
            "<body><section><p>Только текст и ничего кроме текста.</p>\
             <image l:href=\"#gone.jpg\"/></section></body>",
        );
        let parsed = parse(source.as_bytes(), "gone.fb2").expect("the book parses");
        assert!(!parsed.chapters[0].html.contains("<img"));
        assert!(parsed.resources.is_empty());
    }

    #[test]
    fn the_cover_comes_from_the_coverpage() {
        let base64 = pixel_base64();
        let description = format!(
            "<title-info><book-title>С обложкой</book-title>\
             <coverpage><image l:href=\"#front\"/></coverpage></title-info>"
        );
        let source = book(
            &description,
            &format!(
                "<body><section><p>Текст под обложкой, достаточно длинный.</p></section></body>\
                 <binary id=\"front\" content-type=\"image/png\">{base64}</binary>\
                 <binary id=\"plate\" content-type=\"image/png\">{base64}</binary>"
            ),
        );
        let parsed = parse(source.as_bytes(), "oblozhka.fb2").expect("the book parses");
        let cover = parsed.cover.expect("the coverpage names a binary");
        assert_eq!(cover.name, "front");
        assert_eq!(cover.data, PIXEL);
        assert_eq!(parsed.resources.len(), 2);
    }

    #[test]
    fn wrapped_base64_and_a_missing_pad_still_decode() {
        let wrapped = pixel_base64()
            .as_bytes()
            .chunks(16)
            .map(|chunk| String::from_utf8_lossy(chunk).into_owned())
            .collect::<Vec<_>>()
            .join("\n      ");
        let source = book(
            &titled("Обёрнутый"),
            &format!(
                "<body><section><p>Текст рядом с картинкой, вполне читаемый.</p>\
                 <image l:href=\"#p\"/></section></body>\
                 <binary id=\"p\" content-type=\"image/png\">\n      {wrapped}\n  </binary>"
            ),
        );
        let parsed = parse(source.as_bytes(), "wrapped.fb2").expect("the book parses");
        assert_eq!(parsed.resources[0].data, PIXEL);
    }

    #[test]
    fn a_zipped_book_is_unwrapped() {
        let source = book(
            &titled("В архиве"),
            "<body><section><p>Текст внутри архива, вполне читаемый.</p></section></body>",
        );
        let archive = zip_of(&[("kniga.fb2", source.as_bytes())]);
        let parsed = parse(&archive, "kniga.fb2.zip").expect("the archive parses");
        assert_eq!(parsed.meta.title, "В архиве");

        let two = zip_of(&[("a.fb2", source.as_bytes()), ("b.fb2", source.as_bytes())]);
        assert!(matches!(
            parse(&two, "two.fbz"),
            Err(Error::Malformed { .. })
        ));
    }

    #[test]
    fn a_book_without_a_title_falls_back_to_its_filename() {
        let source = book(
            "<title-info><lang>ru</lang></title-info>",
            "<body><section><p>Текст без заголовка, но вполне читаемый.</p></section></body>",
        );
        let parsed = parse(source.as_bytes(), "war_and_peace.fb2").expect("the book parses");
        assert_eq!(parsed.meta.title, "war and peace");
    }

    #[test]
    fn a_file_with_no_body_is_damaged() {
        let source = book(&titled("Пусто"), "");
        assert!(matches!(
            parse(source.as_bytes(), "empty.fb2"),
            Err(Error::Malformed { .. })
        ));
    }

    #[test]
    fn scripts_and_styling_never_reach_a_chapter() {
        let source = book(
            &titled("Опасная"),
            "<body><section><p style=\"color:red\" class=\"red\">Текст.</p>\
             <script>alert('x')</script><p onclick=\"steal()\">Ещё текст, подлиннее.</p>\
             </section></body>",
        );
        let parsed = parse(source.as_bytes(), "danger.fb2").expect("the book parses");
        let html = &parsed.chapters[0].html;
        assert!(!html.contains("script"));
        assert!(!html.contains("alert"));
        assert!(!html.contains("style="));
        assert!(!html.contains("class="));
        assert!(!html.contains("onclick"));
    }

    #[test]
    fn entities_and_cdata_become_text() {
        let source = book(
            &titled("Сущности"),
            "<body><section><p>Тим &amp; Джерри, 5 &lt; 6</p>\
             <p><![CDATA[Внутри CDATA <не тег>]]></p>\
             <p>Неразрывный&#160;пробел</p></section></body>",
        );
        let parsed = parse(source.as_bytes(), "ent.fb2").expect("the book parses");
        let text = text_of(&parsed.chapters[0].html);
        assert!(text.contains("Тим & Джерри, 5 < 6"), "{text}");
        assert!(text.contains("Внутри CDATA <не тег>"), "{text}");
        assert!(text.contains("Неразрывный\u{a0}пробел"), "{text}");
    }

    #[test]
    fn a_table_survives_as_a_table() {
        let source = book(
            &titled("Таблица"),
            "<body><section><table><tr><th>Год</th><th>Событие</th></tr>\
             <tr><td colspan=\"2\">1812</td></tr></table>\
             <p>Подпись под таблицей.</p></section></body>",
        );
        let parsed = parse(source.as_bytes(), "tab.fb2").expect("the book parses");
        let html = &parsed.chapters[0].html;
        assert!(html.contains("<table>"));
        assert!(html.contains("<th>Год</th>"));
        assert!(html.contains("colspan=\"2\""));
    }

    #[test]
    fn a_repeated_id_is_only_a_target_once() {
        let source = book(
            &titled("Повторы"),
            "<body><section id=\"dup\"><p id=\"dup\">Первый абзац, достаточно длинный.</p>\
             <p id=\"dup\">Второй абзац, тоже длинный.</p></section></body>",
        );
        let parsed = parse(source.as_bytes(), "dup.fb2").expect("the book parses");
        assert_eq!(parsed.chapters[0].html.matches("id=\"dup\"").count(), 1);
    }

    #[test]
    fn malformed_documents_do_not_panic() {
        let deep = format!(
            "<FictionBook><body>{}<p>дно</p>{}</body></FictionBook>",
            "<section>".repeat(400),
            "</section>".repeat(400)
        );
        for input in [
            "".to_string(),
            "<".to_string(),
            "<FictionBook>".to_string(),
            "<FictionBook><body><section><p>обрыв".to_string(),
            "<FictionBook><body></p></section></body></FictionBook>".to_string(),
            "<FictionBook><body><section><p>a</p></section></body></FictionBook".to_string(),
            "<?xml version=\"1.0\" encoding=\"nosuchcharset\"?><FictionBook><body/></FictionBook>"
                .to_string(),
            "<FictionBook><binary id=\"x\">не base64!!!</binary><body><section><p>a</p>\
             </section></body></FictionBook>"
                .to_string(),
            deep,
        ] {
            let _ = parse(input.as_bytes(), "broken.fb2");
        }
        let _ = parse(&[0xFF, 0xFE, 0x00, 0x01, 0x02], "broken.fb2");
        let _ = parse(b"PK\x03\x04 not really a zip", "broken.fb2.zip");
    }

    #[test]
    fn a_deeply_nested_book_still_reads() {
        let source = format!(
            "<FictionBook><description><title-info><book-title>Матрёшка</book-title>\
             </title-info></description><body>{}<p>На самом дне лежит текст.</p>{}</body>\
             </FictionBook>",
            "<section>".repeat(200),
            "</section>".repeat(200)
        );
        let parsed = parse(source.as_bytes(), "matryoshka.fb2").expect("the book parses");
        assert_eq!(parsed.meta.title, "Матрёшка");
        assert!(!parsed.chapters.is_empty());
    }

    #[test]
    fn a_whole_book_measures_its_own_text() {
        let source = book(
            &titled("Мера"),
            "<body><section><title><p>Глава</p></title>\
             <p>Строка первая, довольно длинная.</p>\
             <p>Строка вторая, тоже довольно длинная.</p></section></body>",
        );
        let parsed = parse(source.as_bytes(), "mera.fb2").expect("the book parses");
        assert!(!parsed.is_empty());
        assert!(text_length(&parsed.chapters[0].html) > 40);
    }
}
