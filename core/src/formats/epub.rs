//! EPUB parsing.
//!
//! OCF zip: locate `META-INF/container.xml`, read the OPF for metadata,
//! manifest and spine, then the NCX or nav document for the table of contents.
//!
//! See the contract in [`super`] — it is binding, not advisory.

use crate::model::{BookMeta, Chapter, Format, ParsedBook, Resource, TocEntry};
use crate::sanitize;
use crate::{Error, Result};
use quick_xml::events::{BytesEnd, BytesStart, Event};
use quick_xml::{Reader, XmlVersion};
use std::collections::{HashMap, HashSet};
use std::io::{Cursor, Read};

const FORMAT: &str = "EPUB";
const XML: XmlVersion = XmlVersion::Implicit1_0;

/// Encryption algorithms that obfuscate embedded fonts rather than lock the
/// book. Everything else in `encryption.xml` means content we cannot read.
const OBFUSCATION: [&str; 2] = [
    "http://www.idpf.org/2008/embedding",
    "http://ns.adobe.com/pdf/enc#RC",
];

const DOCUMENT_TYPES: [&str; 4] = [
    "application/xhtml+xml",
    "text/html",
    "application/x-dtbook+xml",
    "text/x-oeb1-document",
];

/// Elements dropped with their contents: chrome, scripting and publisher
/// styling. `svg` goes too — an inline illustration is not worth carrying a
/// second markup language into the reading page.
#[rustfmt::skip]
const DROPPED: [&str; 21] = [
    "script", "style", "link", "meta", "base", "title", "iframe", "object", "embed", "applet",
    "form", "input", "button", "select", "textarea", "noscript", "svg", "canvas", "video", "audio",
    "template",
];

/// Elements whose tags are dropped but whose contents are kept.
const UNWRAPPED: [&str; 3] = ["html", "head", "body"];

#[rustfmt::skip]
const VOID: [&str; 14] = [
    "area", "base", "br", "col", "embed", "hr", "img", "input", "link", "meta", "param", "source",
    "track", "wbr",
];

/// Attributes carrying a reference we must resolve.
const REF_ATTRS: [&str; 3] = ["src", "href", "poster"];

/// Attributes dropped outright: they either point outward or carry publisher
/// styling.
const DROPPED_ATTRS: [&str; 4] = ["style", "srcset", "longdesc", "data"];

/// How deep a table of contents may nest before we stop following it.
const MAX_TOC_DEPTH: usize = 12;

/// Parse a EPUB file into the normalised model.
///
/// `source_name` is the original filename or the last path segment of the URL;
/// use it only as a fallback title.
pub fn parse(bytes: &[u8], source_name: &str) -> Result<ParsedBook> {
    let mut zip = Archive::open(bytes)?;
    zip.check_drm()?;

    let opf_path = zip.find_opf()?;
    let opf_bytes = zip.read(&opf_path).ok_or_else(|| {
        Error::malformed(FORMAT, format!("the package file {opf_path} is missing"))
    })?;
    let opf = Opf::parse(&decode(&opf_bytes), &parent_dir(&opf_path));

    let mut docs = spine_documents(&opf, &zip);
    if docs.is_empty() {
        docs = opf
            .items
            .iter()
            .filter(|item| item.is_document() && zip.has(&item.path))
            .cloned()
            .collect();
    }
    let mut seen = HashSet::new();
    docs.retain(|doc| seen.insert(doc.path.clone()));
    if docs.is_empty() {
        return Err(Error::malformed(
            FORMAT,
            "it contains no readable documents",
        ));
    }

    let mut names = Names::default();
    let mut targets: HashMap<String, Target> = HashMap::new();
    for (index, doc) in docs.iter().enumerate() {
        let name = names.assign(&doc.path);
        targets.insert(doc.path.clone(), Target::Chapter { index, name });
    }

    let mut resources = Vec::new();
    for item in &opf.items {
        let Some(mime) = item.image_mime() else {
            continue;
        };
        if targets.contains_key(&item.path) {
            continue;
        }
        let Some(data) = zip.read(&item.path) else {
            continue;
        };
        let name = names.assign(&item.path);
        targets.insert(item.path.clone(), Target::Resource(name.clone()));
        resources.push(Resource { name, mime, data });
    }

    let mut chapters = Vec::with_capacity(docs.len());
    for doc in &docs {
        let dir = parent_dir(&doc.path);
        let text = zip.read(&doc.path).map(|b| decode(&b)).unwrap_or_default();
        let resolve = |reference: &str| resolve_ref(reference, &dir, &doc.path, &targets);
        let body = extract_body(&text, &resolve);
        let html = sanitize::clean_fragment(&sanitize::rewrite_refs(&body, &resolve));
        let id = match targets.get(&doc.path) {
            Some(Target::Chapter { name, .. }) => name.clone(),
            _ => doc.id.clone(),
        };
        chapters.push(Chapter {
            title: first_heading(&html),
            id,
            html,
        });
    }

    let toc = read_toc(&mut zip, &opf, &targets);
    for entry in &toc {
        if let Some(chapter) = chapters.get_mut(entry.chapter) {
            if chapter.title.is_none() && entry.anchor.is_none() {
                chapter.title = Some(entry.title.clone());
            }
        }
    }

    let cover = cover_resource(&opf, &targets, &resources, &mut zip);

    let mut meta = opf.meta;
    if meta.title.trim().is_empty() {
        meta.title = super::title_from_filename(source_name);
    }
    meta.identifier = opf.identifier;

    Ok(ParsedBook {
        meta,
        format: Format::Epub,
        chapters,
        toc,
        cover,
        resources,
    })
}

fn spine_documents(opf: &Opf, zip: &Archive) -> Vec<Item> {
    let by_id: HashMap<&str, &Item> = opf.items.iter().map(|i| (i.id.as_str(), i)).collect();
    opf.spine
        .iter()
        .filter_map(|idref| by_id.get(idref.as_str()).copied())
        .filter(|item| item.is_document() && zip.has(&item.path))
        .cloned()
        .collect()
}

fn cover_resource(
    opf: &Opf,
    targets: &HashMap<String, Target>,
    resources: &[Resource],
    zip: &mut Archive,
) -> Option<Resource> {
    let item = opf
        .items
        .iter()
        .find(|item| item.has_property("cover-image"))
        .or_else(|| {
            opf.cover_id
                .as_deref()
                .and_then(|id| opf.items.iter().find(|item| item.id == id))
        })
        .or_else(|| {
            opf.items.iter().find(|item| {
                item.image_mime().is_some() && item.path.to_lowercase().contains("cover")
            })
        })?;

    if let Some(Target::Resource(name)) = targets.get(&item.path) {
        if let Some(resource) = resources.iter().find(|r| &r.name == name) {
            return Some(resource.clone());
        }
    }
    // A cover pointed at an item the manifest did not describe as an image.
    let data = zip.read(&item.path)?;
    Some(Resource {
        name: slug(base_name(&item.path)),
        mime: item.image_mime().unwrap_or_else(|| item.mime.clone()),
        data,
    })
}

// ---- container -------------------------------------------------------------

struct Archive<'a> {
    zip: zip::ZipArchive<Cursor<&'a [u8]>>,
    /// Normalised path to the entry name as the zip spells it.
    exact: HashMap<String, String>,
    lower: HashMap<String, String>,
}

impl<'a> Archive<'a> {
    fn open(bytes: &'a [u8]) -> Result<Self> {
        let zip = zip::ZipArchive::new(Cursor::new(bytes)).map_err(|e| {
            Error::malformed(FORMAT, format!("the container could not be opened ({e})"))
        })?;
        let mut exact = HashMap::new();
        let mut lower = HashMap::new();
        for name in zip.file_names() {
            if name.ends_with('/') {
                continue;
            }
            let key = normalise(name);
            lower.entry(key.to_lowercase()).or_insert(name.to_string());
            exact.insert(key, name.to_string());
        }
        Ok(Archive { zip, exact, lower })
    }

    fn entry(&self, path: &str) -> Option<&str> {
        let key = normalise(path);
        self.exact
            .get(&key)
            .or_else(|| self.lower.get(&key.to_lowercase()))
            .map(String::as_str)
    }

    fn has(&self, path: &str) -> bool {
        self.entry(path).is_some()
    }

    fn read(&mut self, path: &str) -> Option<Vec<u8>> {
        let name = self.entry(path)?.to_string();
        let mut file = self.zip.by_name(&name).ok()?;
        let mut buf = Vec::new();
        file.read_to_end(&mut buf).ok()?;
        Some(buf)
    }

    fn check_drm(&mut self) -> Result<()> {
        let rights = self.exact.keys().any(|key| {
            let key = key.to_lowercase();
            key.starts_with("meta-inf/") && key.ends_with("rights.xml")
        });
        if rights {
            return Err(Error::Drm);
        }
        let Some(bytes) = self.read("META-INF/encryption.xml") else {
            return Ok(());
        };
        let text = decode(&bytes);
        let mut reader = xml_reader(&text);
        let mut methods = 0usize;
        loop {
            match reader.read_event() {
                Ok(Event::Start(e)) | Ok(Event::Empty(e)) => {
                    if local(&e) == "encryptionmethod" {
                        methods += 1;
                        let algorithm = attr(&e, "algorithm").unwrap_or_default();
                        if !OBFUSCATION.contains(&algorithm.trim()) {
                            return Err(Error::Drm);
                        }
                    }
                }
                Ok(Event::Eof) | Err(_) => break,
                _ => {}
            }
        }
        if methods == 0 {
            return Err(Error::Drm);
        }
        Ok(())
    }

    fn find_opf(&mut self) -> Result<String> {
        if let Some(bytes) = self.read("META-INF/container.xml") {
            let text = decode(&bytes);
            let mut reader = xml_reader(&text);
            let mut candidate = None;
            loop {
                match reader.read_event() {
                    Ok(Event::Start(e)) | Ok(Event::Empty(e)) => {
                        if local(&e) == "rootfile" {
                            if let Some(path) = attr(&e, "full-path") {
                                let path = normalise(&path);
                                if self.has(&path) {
                                    candidate = Some(path);
                                    break;
                                }
                            }
                        }
                    }
                    Ok(Event::Eof) | Err(_) => break,
                    _ => {}
                }
            }
            if let Some(path) = candidate {
                return Ok(path);
            }
        }
        // Hand-made files often ship a broken container; the package is still
        // findable by extension.
        let mut packages: Vec<&String> = self
            .exact
            .keys()
            .filter(|key| key.to_lowercase().ends_with(".opf"))
            .collect();
        packages.sort();
        packages
            .first()
            .map(|path| (*path).clone())
            .ok_or_else(|| Error::malformed(FORMAT, "there is no package file in the container"))
    }
}

// ---- package ---------------------------------------------------------------

#[derive(Debug, Clone)]
struct Item {
    id: String,
    path: String,
    mime: String,
    properties: String,
}

impl Item {
    fn is_document(&self) -> bool {
        let mime = self.mime.to_lowercase();
        DOCUMENT_TYPES.contains(&mime.as_str())
            || (mime.is_empty()
                && matches!(
                    extension(&self.path).as_str(),
                    "xhtml" | "html" | "htm" | "xht"
                ))
    }

    /// The image type of this item, trusting the extension over a declared
    /// type that is not an image — sloppy packagers label art
    /// `application/octet-stream`.
    fn image_mime(&self) -> Option<String> {
        if self.mime.to_lowercase().starts_with("image/") {
            return Some(self.mime.clone());
        }
        match self.mime_from_extension() {
            mime if mime.is_empty() => None,
            mime => Some(mime),
        }
    }

    fn mime_from_extension(&self) -> String {
        match extension(&self.path).as_str() {
            "jpg" | "jpeg" => "image/jpeg",
            "png" => "image/png",
            "gif" => "image/gif",
            "svg" => "image/svg+xml",
            "webp" => "image/webp",
            "bmp" => "image/bmp",
            "tif" | "tiff" => "image/tiff",
            _ => "",
        }
        .to_string()
    }

    fn has_property(&self, property: &str) -> bool {
        self.properties
            .split_whitespace()
            .any(|p| p.eq_ignore_ascii_case(property))
    }
}

/// A `dc:*` element being read: its local name, its attributes, and the text
/// collected so far.
type Collecting = (String, Vec<(String, String)>, String);

#[derive(Default)]
struct Opf {
    meta: BookMeta,
    items: Vec<Item>,
    spine: Vec<String>,
    ncx_id: Option<String>,
    cover_id: Option<String>,
    identifier: Option<String>,
}

impl Opf {
    fn parse(text: &str, dir: &str) -> Opf {
        let mut opf = Opf::default();
        let mut reader = xml_reader(text);
        let mut unique_id = None;
        let mut identifiers: Vec<(Option<String>, String)> = Vec::new();
        let mut dates: Vec<(String, String)> = Vec::new();
        let mut in_metadata = false;
        let mut current: Option<Collecting> = None;

        loop {
            let event = reader.read_event();
            match event {
                Ok(Event::Start(ref e)) | Ok(Event::Empty(ref e)) => {
                    let name = local(e);
                    let attrs = attributes(e);
                    let empty = matches!(event, Ok(Event::Empty(_)));
                    match name.as_str() {
                        "package" => unique_id = value(&attrs, "unique-identifier"),
                        "metadata" => in_metadata = true,
                        "manifest" => in_metadata = false,
                        "spine" => {
                            in_metadata = false;
                            opf.ncx_id = value(&attrs, "toc").filter(|id| !id.is_empty());
                        }
                        "item" => {
                            if let Some(href) = value(&attrs, "href") {
                                opf.items.push(Item {
                                    id: value(&attrs, "id").unwrap_or_default(),
                                    path: join(dir, &href),
                                    mime: value(&attrs, "media-type").unwrap_or_default(),
                                    properties: value(&attrs, "properties").unwrap_or_default(),
                                });
                            }
                        }
                        "itemref" => {
                            if let Some(idref) = value(&attrs, "idref") {
                                opf.spine.push(idref);
                            }
                        }
                        // EPUB 2 names the cover here rather than on the item.
                        "meta" if in_metadata => {
                            let named = value(&attrs, "name").unwrap_or_default();
                            if named.eq_ignore_ascii_case("cover") {
                                opf.cover_id = value(&attrs, "content").filter(|c| !c.is_empty());
                            }
                        }
                        _ if in_metadata && !empty => current = Some((name, attrs, String::new())),
                        _ => {}
                    }
                }
                Ok(Event::Text(ref t)) => {
                    if let Some((_, _, text)) = current.as_mut() {
                        if let Ok(chunk) = t.xml_content(XML) {
                            text.push_str(&chunk);
                        }
                    }
                }
                Ok(Event::GeneralRef(ref r)) => {
                    if let Some((_, _, text)) = current.as_mut() {
                        text.push_str(&reference_text(r));
                    }
                }
                Ok(Event::End(ref e)) => {
                    let closing = local_end(e);
                    if closing == "metadata" {
                        in_metadata = false;
                        current = None;
                        continue;
                    }
                    let Some((open, attrs, raw)) = current.take() else {
                        continue;
                    };
                    if open != closing {
                        continue;
                    }
                    let text = collapse(&raw);
                    match open.as_str() {
                        "title" if opf.meta.title.is_empty() => opf.meta.title = text,
                        "creator" if !text.is_empty() => {
                            let role = value(&attrs, "role").unwrap_or_default();
                            if role.is_empty() || role.eq_ignore_ascii_case("aut") {
                                opf.meta.authors.push(text);
                            }
                        }
                        "language" if !text.is_empty() && opf.meta.language.is_none() => {
                            opf.meta.language = Some(text)
                        }
                        "publisher" if !text.is_empty() && opf.meta.publisher.is_none() => {
                            opf.meta.publisher = Some(text)
                        }
                        "description" if !text.is_empty() && opf.meta.description.is_none() => {
                            opf.meta.description = Some(text)
                        }
                        "date" if !text.is_empty() => {
                            dates.push((value(&attrs, "event").unwrap_or_default(), text))
                        }
                        "identifier" if !text.is_empty() => {
                            identifiers.push((value(&attrs, "id"), text))
                        }
                        _ => {}
                    }
                }
                Ok(Event::Eof) | Err(_) => break,
                _ => {}
            }
        }

        // Converters stamp their own date on every file they touch; only the
        // one marked as the publication date means what the colophon says.
        opf.meta.published = dates
            .iter()
            .find(|(event, _)| event.eq_ignore_ascii_case("publication"))
            .or_else(|| dates.first())
            .map(|(_, value)| value.clone());

        opf.identifier = unique_id
            .as_deref()
            .and_then(|want| {
                identifiers
                    .iter()
                    .find(|(id, _)| id.as_deref() == Some(want))
            })
            .or_else(|| identifiers.first())
            .map(|(_, value)| value.clone());

        opf
    }
}

fn value(attrs: &[(String, String)], name: &str) -> Option<String> {
    attrs
        .iter()
        .find(|(key, _)| key == name)
        .map(|(_, value)| value.clone())
}

// ---- references ------------------------------------------------------------

enum Target {
    Chapter { index: usize, name: String },
    Resource(String),
}

#[derive(Default)]
struct Names {
    used: HashSet<String>,
}

impl Names {
    fn assign(&mut self, path: &str) -> String {
        let base = slug(base_name(path));
        let mut candidate = base.clone();
        let mut n = 2;
        while !self.used.insert(candidate.clone()) {
            candidate = format!("{n}-{base}");
            n += 1;
        }
        candidate
    }
}

fn resolve_ref(
    reference: &str,
    dir: &str,
    self_path: &str,
    targets: &HashMap<String, Target>,
) -> Option<String> {
    let reference = unescape(reference.trim());
    if reference.is_empty() {
        return None;
    }
    if reference.starts_with('#') || reference.starts_with("res:") {
        return Some(reference);
    }
    if let Some(scheme) = scheme_of(&reference) {
        return if scheme == "mailto" {
            Some(reference)
        } else {
            None
        };
    }
    let (path, fragment) = match reference.split_once('#') {
        Some((path, fragment)) => (path, Some(fragment)),
        None => (reference.as_str(), None),
    };
    let path = join(dir, path);
    match targets.get(&path)? {
        Target::Resource(name) => Some(format!("res:{name}")),
        Target::Chapter { name, .. } => {
            if path == normalise(self_path) {
                fragment.map(|fragment| format!("#{fragment}"))
            } else {
                Some(match fragment {
                    Some(fragment) => format!("res:{name}#{fragment}"),
                    None => format!("res:{name}"),
                })
            }
        }
    }
}

fn scheme_of(reference: &str) -> Option<String> {
    let colon = reference.find(':')?;
    let scheme = &reference[..colon];
    if scheme.is_empty() || scheme.contains('/') {
        return None;
    }
    if !scheme.starts_with(|c: char| c.is_ascii_alphabetic()) {
        return None;
    }
    if !scheme
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.'))
    {
        return None;
    }
    Some(scheme.to_lowercase())
}

/// Resolve `reference` against `dir`, percent-decoding and collapsing `.` and
/// `..` as it goes.
fn join(dir: &str, reference: &str) -> String {
    if reference.starts_with('/') || dir.is_empty() {
        normalise(reference)
    } else {
        normalise(&format!("{dir}/{reference}"))
    }
}

fn normalise(path: &str) -> String {
    let decoded = percent_encoding::percent_decode_str(path).decode_utf8_lossy();
    let mut segments: Vec<&str> = Vec::new();
    for segment in decoded.split('/') {
        match segment {
            "" | "." => {}
            ".." => {
                segments.pop();
            }
            other => segments.push(other),
        }
    }
    segments.join("/")
}

fn parent_dir(path: &str) -> String {
    match path.rfind('/') {
        Some(cut) => path[..cut].to_string(),
        None => String::new(),
    }
}

fn base_name(path: &str) -> &str {
    path.rsplit('/').next().unwrap_or(path)
}

fn extension(path: &str) -> String {
    base_name(path)
        .rsplit_once('.')
        .map(|(_, ext)| ext.to_lowercase())
        .unwrap_or_default()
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
        "resource".to_string()
    } else {
        trimmed.to_string()
    }
}

// ---- chapter html ----------------------------------------------------------

struct Tag {
    name: String,
    closing: bool,
    self_closing: bool,
    attrs: Vec<(String, String)>,
}

/// Take the body of an XHTML document, dropping chrome and scripting and
/// resolving every reference through `resolve`.
///
/// The references are resolved here rather than left to [`sanitize`] alone
/// because this is the only place that knows what the container held; the
/// sanitiser then runs over the result as the security boundary.
fn extract_body(document: &str, resolve: &dyn Fn(&str) -> Option<String>) -> String {
    let lower = document.to_ascii_lowercase();
    let start = match lower.find("<body") {
        Some(at) => match document[at..].find('>') {
            Some(offset) => at + offset + 1,
            None => return String::new(),
        },
        None => 0,
    };
    let end = match lower[start..].find("</body") {
        Some(at) => start + at,
        None => document.len(),
    };

    let mut out = String::with_capacity(end.saturating_sub(start));
    let mut at = start;
    while at < end {
        let Some(next) = document[at..end].find('<').map(|off| at + off) else {
            out.push_str(&document[at..end]);
            break;
        };
        out.push_str(&document[at..next]);

        if lower[next..].starts_with("<!--") {
            at = skip_to(document, next + 4, "-->");
            continue;
        }
        if lower[next..].starts_with("<!") || lower[next..].starts_with("<?") {
            at = skip_to(document, next + 2, ">");
            continue;
        }

        let Some((tag, after)) = parse_tag(document, next) else {
            // A `<` that opens no tag is a character the author meant.
            out.push_str("&lt;");
            at = next + 1;
            continue;
        };

        if DROPPED.contains(&tag.name.as_str()) {
            at = if tag.closing || tag.self_closing || VOID.contains(&tag.name.as_str()) {
                after
            } else {
                skip_element(document, &lower, after, &tag.name)
            };
            continue;
        }
        if UNWRAPPED.contains(&tag.name.as_str()) {
            at = after;
            continue;
        }
        if let Some(rendered) = render_tag(&tag, resolve) {
            out.push_str(&rendered);
        }
        at = after;
    }
    out
}

/// Write a tag back out with its references resolved. `None` drops the tag
/// entirely, which is what an image with no reachable file deserves; an anchor
/// that cannot be resolved keeps its text and loses only the `href`.
fn render_tag(tag: &Tag, resolve: &dyn Fn(&str) -> Option<String>) -> Option<String> {
    if tag.closing {
        return Some(format!("</{}>", tag.name));
    }
    let mut attrs = String::new();
    for (key, value) in &tag.attrs {
        if key.starts_with("on") || DROPPED_ATTRS.contains(&key.as_str()) {
            continue;
        }
        if REF_ATTRS.contains(&key.as_str()) {
            match resolve(value) {
                Some(resolved) => attrs.push_str(&format!(" {key}=\"{}\"", escape_attr(&resolved))),
                None if tag.name == "img" => return None,
                None => {}
            }
            continue;
        }
        attrs.push_str(&format!(" {key}=\"{}\"", requote(value)));
    }
    let close = if tag.self_closing || VOID.contains(&tag.name.as_str()) {
        " /"
    } else {
        ""
    };
    Some(format!("<{}{attrs}{close}>", tag.name))
}

/// Read one tag starting at `at`, returning it and the offset just past it.
/// Namespace prefixes are dropped from element and attribute names alike, so
/// `epub:type` arrives as `type` and `xlink:href` as `href`.
fn parse_tag(source: &str, at: usize) -> Option<(Tag, usize)> {
    let bytes = source.as_bytes();
    if bytes.get(at) != Some(&b'<') {
        return None;
    }
    let mut i = at + 1;
    let closing = bytes.get(i) == Some(&b'/');
    if closing {
        i += 1;
    }
    let name_start = i;
    while i < bytes.len() && (bytes[i].is_ascii_alphanumeric() || matches!(bytes[i], b':' | b'-')) {
        i += 1;
    }
    if i == name_start {
        return None;
    }
    let name = local_of(&source[name_start..i]);

    let mut attrs = Vec::new();
    let mut self_closing = false;
    loop {
        while i < bytes.len() && bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        match bytes.get(i) {
            None => return None,
            Some(b'>') => {
                i += 1;
                break;
            }
            Some(b'/') => {
                if bytes.get(i + 1) == Some(&b'>') {
                    self_closing = true;
                    i += 2;
                    break;
                }
                i += 1;
                continue;
            }
            _ => {}
        }

        let key_start = i;
        while i < bytes.len()
            && !bytes[i].is_ascii_whitespace()
            && !matches!(bytes[i], b'=' | b'>' | b'/')
        {
            i += 1;
        }
        if i == key_start {
            i += 1;
            continue;
        }
        let key = local_of(&source[key_start..i]);

        while i < bytes.len() && bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        let mut value = String::new();
        if bytes.get(i) == Some(&b'=') {
            i += 1;
            while i < bytes.len() && bytes[i].is_ascii_whitespace() {
                i += 1;
            }
            match bytes.get(i) {
                Some(&quote @ (b'"' | b'\'')) => {
                    i += 1;
                    let value_start = i;
                    while i < bytes.len() && bytes[i] != quote {
                        i += 1;
                    }
                    value = source[value_start..i].to_string();
                    if i < bytes.len() {
                        i += 1;
                    }
                }
                _ => {
                    let value_start = i;
                    while i < bytes.len()
                        && !bytes[i].is_ascii_whitespace()
                        && !matches!(bytes[i], b'>' | b'/')
                    {
                        i += 1;
                    }
                    value = source[value_start..i].to_string();
                }
            }
        }
        attrs.push((key, value));
    }

    Some((
        Tag {
            name,
            closing,
            self_closing,
            attrs,
        },
        i,
    ))
}

fn local_of(name: &str) -> String {
    let lowered = name.to_ascii_lowercase();
    match lowered.rsplit_once(':') {
        Some((_, local)) if !local.is_empty() => local.to_string(),
        _ => lowered,
    }
}

/// Offset just past the `</name>` closing an element opened before `from`.
fn skip_element(source: &str, lower: &str, from: usize, name: &str) -> usize {
    let open = format!("<{name}");
    let close = format!("</{name}");
    let mut depth = 1usize;
    let mut at = from.min(source.len());
    while at < source.len() {
        let next_open = lower[at..].find(&open).map(|off| at + off);
        let Some(next_close) = lower[at..].find(&close).map(|off| at + off) else {
            return source.len();
        };
        match next_open {
            Some(open_at) if open_at < next_close => {
                depth += 1;
                at = open_at + open.len();
            }
            _ => {
                depth -= 1;
                at = skip_to(source, next_close, ">");
                if depth == 0 {
                    return at;
                }
            }
        }
    }
    source.len()
}

fn skip_to(source: &str, from: usize, needle: &str) -> usize {
    let from = from.min(source.len());
    match source[from..].find(needle) {
        Some(at) => from + at + needle.len(),
        None => source.len(),
    }
}

/// A resolved reference is plain text and needs escaping in full.
fn escape_attr(value: &str) -> String {
    value
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('"', "&quot;")
}

/// A value copied out of the document is still escaped; it only needs whatever
/// would break the tag we are writing it back into.
fn requote(value: &str) -> String {
    value.replace('<', "&lt;").replace('"', "&quot;")
}

fn first_heading(html: &str) -> Option<String> {
    let lower = html.to_ascii_lowercase();
    let open = ["<h1", "<h2", "<h3", "<h4", "<h5", "<h6"]
        .iter()
        .filter_map(|tag| lower.find(tag))
        .min()?;
    let text_start = open + lower[open..].find('>')? + 1;
    let text_end = text_start + lower[text_start..].find("</h")?;
    let title = collapse(&strip_tags(&html[text_start..text_end]));
    if title.is_empty() {
        None
    } else {
        Some(title)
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
    unescape(&out)
}

fn collapse(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn unescape(text: &str) -> String {
    if !text.contains('&') {
        return text.to_string();
    }
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find('&') {
        out.push_str(&rest[..at]);
        let tail = &rest[at..];
        let end = tail.find(';').filter(|end| *end <= 10);
        match end.map(|end| (&tail[1..end], end)) {
            Some((entity, end)) => {
                match resolve_entity(entity) {
                    Some(ch) => out.push_str(&ch),
                    None => out.push_str(&tail[..=end]),
                }
                rest = &tail[end + 1..];
            }
            None => {
                out.push('&');
                rest = &tail[1..];
            }
        }
    }
    out.push_str(rest);
    out
}

fn resolve_entity(entity: &str) -> Option<String> {
    if let Some(number) = entity.strip_prefix('#') {
        let code = match number.strip_prefix(['x', 'X']) {
            Some(hex) => u32::from_str_radix(hex, 16).ok()?,
            None => number.parse().ok()?,
        };
        return char::from_u32(code).map(String::from);
    }
    match entity {
        "amp" => Some("&".into()),
        "lt" => Some("<".into()),
        "gt" => Some(">".into()),
        "quot" => Some("\"".into()),
        "apos" => Some("'".into()),
        "nbsp" => Some("\u{a0}".into()),
        _ => None,
    }
}

// ---- table of contents -----------------------------------------------------

#[derive(Default)]
struct RawEntry {
    title: String,
    href: Option<String>,
    children: Vec<RawEntry>,
}

fn read_toc(zip: &mut Archive, opf: &Opf, targets: &HashMap<String, Target>) -> Vec<TocEntry> {
    let nav = opf
        .items
        .iter()
        .find(|item| item.has_property("nav"))
        .cloned();
    if let Some(item) = nav {
        if let Some(bytes) = zip.read(&item.path) {
            let dir = parent_dir(&item.path);
            let entries = to_entries(&read_nav(&decode(&bytes)), &dir, targets, 0);
            if !entries.is_empty() {
                return entries;
            }
        }
    }

    let ncx = opf
        .ncx_id
        .as_deref()
        .and_then(|id| opf.items.iter().find(|item| item.id == id))
        .or_else(|| {
            opf.items
                .iter()
                .find(|item| item.mime.eq_ignore_ascii_case("application/x-dtbncx+xml"))
        })
        .cloned();
    if let Some(item) = ncx {
        if let Some(bytes) = zip.read(&item.path) {
            let dir = parent_dir(&item.path);
            return to_entries(&read_ncx(&decode(&bytes)), &dir, targets, 0);
        }
    }
    Vec::new()
}

/// An entry that names no document we have is dropped, but its children are
/// promoted rather than buried with it: a broken part heading should not cost
/// us the chapters underneath it.
fn to_entries(
    raw: &[RawEntry],
    dir: &str,
    targets: &HashMap<String, Target>,
    depth: usize,
) -> Vec<TocEntry> {
    if depth > MAX_TOC_DEPTH {
        return Vec::new();
    }
    let mut out = Vec::new();
    for entry in raw {
        let children = to_entries(&entry.children, dir, targets, depth + 1);
        let title = collapse(&unescape(&entry.title));
        let placed = entry
            .href
            .as_deref()
            .and_then(|href| chapter_of(href, dir, targets));
        match placed {
            Some((chapter, anchor)) if !title.is_empty() => out.push(TocEntry {
                title,
                chapter,
                anchor,
                children,
            }),
            _ => out.extend(children),
        }
    }
    out
}

fn chapter_of(
    href: &str,
    dir: &str,
    targets: &HashMap<String, Target>,
) -> Option<(usize, Option<String>)> {
    let href = unescape(href.trim());
    if href.is_empty() || scheme_of(&href).is_some() {
        return None;
    }
    let (path, fragment) = match href.split_once('#') {
        Some((path, fragment)) => (path, Some(fragment.to_string())),
        None => (href.as_str(), None),
    };
    if path.is_empty() {
        return None;
    }
    match targets.get(&join(dir, path))? {
        Target::Chapter { index, .. } => Some((*index, fragment.filter(|f| !f.is_empty()))),
        Target::Resource(_) => None,
    }
}

fn read_nav(document: &str) -> Vec<RawEntry> {
    let mut reader = xml_reader(document);
    let mut in_toc = false;
    loop {
        match reader.read_event() {
            Ok(Event::Start(ref e)) => match local(e).as_str() {
                "nav" => {
                    let kind = attr(e, "type").unwrap_or_default();
                    in_toc = kind.is_empty() || kind.eq_ignore_ascii_case("toc");
                }
                "ol" if in_toc => return read_nav_list(&mut reader, 0),
                _ => {}
            },
            Ok(Event::Eof) | Err(_) => return Vec::new(),
            _ => {}
        }
    }
}

fn read_nav_list(reader: &mut Reader<&[u8]>, depth: usize) -> Vec<RawEntry> {
    let mut out = Vec::new();
    loop {
        match reader.read_event() {
            Ok(Event::Start(ref e)) => match local(e).as_str() {
                "li" if depth <= MAX_TOC_DEPTH => out.push(read_nav_item(reader, depth)),
                "ol" if depth <= MAX_TOC_DEPTH => out.extend(read_nav_list(reader, depth + 1)),
                name @ ("li" | "ol") => skip_subtree(reader, name),
                _ => {}
            },
            Ok(Event::End(ref e)) if local_end(e) == "ol" => break,
            Ok(Event::Eof) | Err(_) => break,
            _ => {}
        }
    }
    out
}

fn read_nav_item(reader: &mut Reader<&[u8]>, depth: usize) -> RawEntry {
    let mut entry = RawEntry::default();
    let mut in_label = false;
    loop {
        match reader.read_event() {
            Ok(Event::Start(ref e)) => match local(e).as_str() {
                "a" | "span" => {
                    if entry.href.is_none() {
                        entry.href = attr(e, "href");
                    }
                    in_label = entry.title.trim().is_empty();
                }
                "ol" => entry.children = read_nav_list(reader, depth + 1),
                _ => {}
            },
            Ok(Event::Text(ref t)) if in_label => {
                if let Ok(text) = t.xml_content(XML) {
                    entry.title.push_str(&text);
                }
            }
            Ok(Event::GeneralRef(ref r)) if in_label => entry.title.push_str(&reference_text(r)),
            Ok(Event::End(ref e)) => match local_end(e).as_str() {
                "a" | "span" => in_label = false,
                "li" => break,
                _ => {}
            },
            Ok(Event::Eof) | Err(_) => break,
            _ => {}
        }
    }
    entry
}

fn read_ncx(document: &str) -> Vec<RawEntry> {
    let mut reader = xml_reader(document);
    loop {
        match reader.read_event() {
            Ok(Event::Start(ref e)) if local(e) == "navmap" => {
                return read_nav_points(&mut reader, 0)
            }
            Ok(Event::Eof) | Err(_) => return Vec::new(),
            _ => {}
        }
    }
}

/// Read sibling `navPoint`s up to the end of the element that encloses them.
fn read_nav_points(reader: &mut Reader<&[u8]>, depth: usize) -> Vec<RawEntry> {
    let mut out = Vec::new();
    loop {
        match reader.read_event() {
            Ok(Event::Start(ref e)) if local(e) == "navpoint" => {
                if depth <= MAX_TOC_DEPTH {
                    out.push(read_nav_point(reader, depth));
                } else {
                    skip_subtree(reader, "navpoint");
                }
            }
            Ok(Event::End(_)) | Ok(Event::Eof) | Err(_) => break,
            _ => {}
        }
    }
    out
}

fn read_nav_point(reader: &mut Reader<&[u8]>, depth: usize) -> RawEntry {
    let mut entry = RawEntry::default();
    let mut in_text = false;
    loop {
        match reader.read_event() {
            Ok(Event::Start(ref e)) if local(e) == "navpoint" => {
                if depth <= MAX_TOC_DEPTH {
                    entry.children.push(read_nav_point(reader, depth + 1));
                } else {
                    skip_subtree(reader, "navpoint");
                }
            }
            Ok(Event::Start(ref e)) | Ok(Event::Empty(ref e)) => match local(e).as_str() {
                "content" => {
                    if entry.href.is_none() {
                        entry.href = attr(e, "src");
                    }
                }
                "text" => in_text = entry.title.trim().is_empty(),
                _ => {}
            },
            Ok(Event::Text(ref t)) if in_text => {
                if let Ok(text) = t.xml_content(XML) {
                    entry.title.push_str(&text);
                }
            }
            Ok(Event::GeneralRef(ref r)) if in_text => entry.title.push_str(&reference_text(r)),
            Ok(Event::End(ref e)) => match local_end(e).as_str() {
                "text" => in_text = false,
                "navpoint" => break,
                _ => {}
            },
            Ok(Event::Eof) | Err(_) => break,
            _ => {}
        }
    }
    entry
}

/// Consume events to the end of the open `name` element, without recursing.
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

// ---- xml and text ----------------------------------------------------------

fn xml_reader(text: &str) -> Reader<&[u8]> {
    let mut reader = Reader::from_reader(text.as_bytes());
    let config = reader.config_mut();
    config.check_end_names = false;
    config.allow_unmatched_ends = true;
    config.allow_dangling_amp = true;
    reader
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
        .find(|(key, _)| key == name)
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
    r.decode()
        .ok()
        .and_then(|name| resolve_entity(&name))
        .unwrap_or_default()
}

fn decode(bytes: &[u8]) -> String {
    if let Some((encoding, bom)) = encoding_rs::Encoding::for_bom(bytes) {
        return encoding
            .decode_without_bom_handling(&bytes[bom..])
            .0
            .into_owned();
    }
    let encoding = declared_encoding(bytes).unwrap_or(encoding_rs::UTF_8);
    let (text, malformed) = encoding.decode_without_bom_handling(bytes);
    if !malformed {
        return text.into_owned();
    }
    let mut detector = chardetng::EncodingDetector::new(chardetng::Iso2022JpDetection::Deny);
    detector.feed(bytes, true);
    detector
        .guess(None, chardetng::Utf8Detection::Allow)
        .decode_without_bom_handling(bytes)
        .0
        .into_owned()
}

fn declared_encoding(bytes: &[u8]) -> Option<&'static encoding_rs::Encoding> {
    let head = &bytes[..bytes.len().min(2048)];
    let head = String::from_utf8_lossy(head).to_lowercase();
    for key in ["encoding=", "charset="] {
        let Some(at) = head.find(key) else { continue };
        let rest = head[at + key.len()..].trim_start_matches(['"', '\'', ' ']);
        let label: String = rest
            .chars()
            .take_while(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.' | ':'))
            .collect();
        if let Some(encoding) = encoding_rs::Encoding::for_label(label.as_bytes()) {
            return Some(encoding);
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::text_length;
    use std::io::Write;

    const ALICE: &[u8] = include_bytes!("../../tests/fixtures/alice.epub");

    fn epub(files: &[(&str, &[u8])]) -> Vec<u8> {
        let options = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Stored);
        let mut writer = zip::ZipWriter::new(Cursor::new(Vec::new()));
        for (name, data) in files {
            writer.start_file(*name, options).expect("zip entry");
            writer.write_all(data).expect("zip write");
        }
        writer.finish().expect("zip finish").into_inner()
    }

    fn container(opf_path: &str) -> Vec<u8> {
        format!(
            r#"<?xml version="1.0"?>
            <container xmlns="urn:oasis:names:tc:opendocument:xmlns:container" version="1.0">
              <rootfiles><rootfile full-path="{opf_path}"
                media-type="application/oebps-package+xml"/></rootfiles>
            </container>"#
        )
        .into_bytes()
    }

    fn page(body: &str) -> Vec<u8> {
        format!(
            r#"<?xml version="1.0" encoding="utf-8"?>
            <html xmlns="http://www.w3.org/1999/xhtml">
              <head><title>chrome</title><link rel="stylesheet" href="s.css"/></head>
              <body>{body}</body>
            </html>"#
        )
        .into_bytes()
    }

    /// A package with one spine document per body given, and nothing else.
    fn minimal(bodies: &[&str]) -> Vec<u8> {
        let mut manifest = String::new();
        let mut spine = String::new();
        let mut pages: Vec<(String, Vec<u8>)> = Vec::new();
        for (n, body) in bodies.iter().enumerate() {
            manifest.push_str(&format!(
                r#"<item id="c{n}" href="c{n}.xhtml" media-type="application/xhtml+xml"/>"#
            ));
            spine.push_str(&format!(r#"<itemref idref="c{n}"/>"#));
            pages.push((format!("OEBPS/c{n}.xhtml"), page(body)));
        }
        let opf = format!(
            r#"<?xml version="1.0"?>
            <package xmlns="http://www.idpf.org/2007/opf" version="3.0" unique-identifier="pub">
              <metadata xmlns:dc="http://purl.org/dc/elements/1.1/">
                <dc:title>A Small Book</dc:title>
                <dc:creator>A Writer</dc:creator>
                <dc:language>en</dc:language>
                <dc:identifier id="pub">urn:uuid:small</dc:identifier>
              </metadata>
              <manifest>{manifest}</manifest>
              <spine>{spine}</spine>
            </package>"#
        );
        let container = container("OEBPS/content.opf");
        let mut members: Vec<(&str, &[u8])> = vec![
            ("mimetype", b"application/epub+zip"),
            ("META-INF/container.xml", &container),
            ("OEBPS/content.opf", opf.as_bytes()),
        ];
        for (name, data) in &pages {
            members.push((name.as_str(), data.as_slice()));
        }
        epub(&members)
    }

    #[test]
    fn alice_carries_her_metadata() {
        let book = parse(ALICE, "alice.epub").expect("alice parses");
        assert_eq!(book.meta.title, "Alice's Adventures in Wonderland");
        assert_eq!(book.meta.authors, vec!["Lewis Carroll".to_string()]);
        assert_eq!(book.meta.language.as_deref(), Some("en"));
        assert_eq!(book.meta.published.as_deref(), Some("2008-06-27"));
        assert_eq!(
            book.meta.identifier.as_deref(),
            Some("http://www.gutenberg.org/11")
        );
        assert!(
            (10..=20).contains(&book.chapters.len()),
            "got {} chapters",
            book.chapters.len()
        );
        assert!(!book.is_empty());
    }

    #[test]
    fn alice_opens_with_prose() {
        let book = parse(ALICE, "alice.epub").expect("alice parses");
        // The spine opens with the cover wrapper and the Gutenberg front
        // matter, so the first chapter proper is the third document.
        let first = sanitize::text_of(&book.chapters[2].html);
        assert!(
            first.contains("Alice was beginning to get very tired"),
            "chapter 2 reads: {}",
            first.chars().take(120).collect::<String>()
        );
        assert_eq!(
            book.chapters[2].title.as_deref(),
            Some("CHAPTER I. Down the Rabbit-Hole")
        );
    }

    #[test]
    fn alice_keeps_her_contents_and_her_cover() {
        let book = parse(ALICE, "alice.epub").expect("alice parses");
        let titles: Vec<&str> = book.toc.iter().map(|e| e.title.as_str()).collect();
        assert!(
            titles.iter().any(|t| t.contains("Down the Rabbit-Hole")),
            "toc: {titles:?}"
        );
        assert!(
            book.toc.len() >= 12,
            "expected the whole contents, got {}",
            book.toc.len()
        );
        for entry in &book.toc {
            assert!(entry.chapter < book.chapters.len());
        }
        let cover = book.cover.expect("alice has a cover");
        assert_eq!(cover.mime, "image/jpeg");
        assert!(cover.data.starts_with(&[0xff, 0xd8]), "not a jpeg");
    }

    #[test]
    fn no_chapter_keeps_a_remote_reference_or_a_stylesheet() {
        let book = parse(ALICE, "alice.epub").expect("alice parses");
        for chapter in &book.chapters {
            for forbidden in ["<script", "<style", "http://", "https://", "class="] {
                assert!(
                    !chapter.html.contains(forbidden),
                    "{} contains {forbidden}",
                    chapter.id
                );
            }
        }
    }

    #[test]
    fn an_image_is_carried_as_a_resource_and_referenced_by_name() {
        let book = parse(ALICE, "alice.epub").expect("alice parses");
        let cover = book
            .resources
            .iter()
            .find(|r| r.mime == "image/jpeg")
            .expect("the cover jpeg is a resource");
        assert!(
            book.chapters
                .iter()
                .any(|c| c.html.contains(&format!("res:{}", cover.name))),
            "nothing points at the cover"
        );
    }

    #[test]
    fn a_book_without_a_container_is_still_read() {
        let opf = br#"<?xml version="1.0"?>
        <package xmlns="http://www.idpf.org/2007/opf" version="2.0">
          <metadata xmlns:dc="http://purl.org/dc/elements/1.1/">
            <dc:title>Loose Pages</dc:title>
          </metadata>
          <manifest>
            <item id="a" href="a.xhtml" media-type="application/xhtml+xml"/>
          </manifest>
          <spine><itemref idref="a"/></spine>
        </package>"#;
        let body = page("<p>The container was never written, but the package was.</p>");
        let bytes = epub(&[("book.opf", opf), ("a.xhtml", &body)]);
        let book = parse(&bytes, "loose.epub").expect("parses without a container");
        assert_eq!(book.meta.title, "Loose Pages");
        assert_eq!(book.chapters.len(), 1);
    }

    #[test]
    fn a_broken_spine_falls_back_to_the_manifest() {
        let opf = br#"<?xml version="1.0"?>
        <package xmlns="http://www.idpf.org/2007/opf" version="2.0">
          <metadata xmlns:dc="http://purl.org/dc/elements/1.1/"><dc:title>T</dc:title></metadata>
          <manifest>
            <item id="a" href="a.xhtml" media-type="application/xhtml+xml"/>
          </manifest>
          <spine><itemref idref="nothing-by-that-name"/></spine>
        </package>"#;
        let body = page("<p>Still a readable page despite the spine.</p>");
        let bytes = epub(&[
            ("META-INF/container.xml", &container("content.opf")),
            ("content.opf", opf),
            ("a.xhtml", &body),
        ]);
        let book = parse(&bytes, "t.epub").expect("falls back");
        assert_eq!(book.chapters.len(), 1);
    }

    #[test]
    fn a_package_with_no_title_falls_back_to_the_filename() {
        let opf = br#"<?xml version="1.0"?>
        <package xmlns="http://www.idpf.org/2007/opf" version="2.0">
          <metadata xmlns:dc="http://purl.org/dc/elements/1.1/"/>
          <manifest><item id="a" href="a.xhtml" media-type="application/xhtml+xml"/></manifest>
          <spine><itemref idref="a"/></spine>
        </package>"#;
        let body = page("<p>Prose with nothing to name it but the file it came in.</p>");
        let bytes = epub(&[
            ("META-INF/container.xml", &container("content.opf")),
            ("content.opf", opf),
            ("a.xhtml", &body),
        ]);
        let book = parse(&bytes, "the_long_afternoon.epub").expect("parses");
        assert_eq!(book.meta.title, "the long afternoon");
        assert!(book.meta.authors.is_empty());
        assert!(book.meta.language.is_none());
    }

    #[test]
    fn scripting_and_styling_never_reach_a_chapter() {
        let bytes = minimal(&[concat!(
            r#"<p onclick="steal()" style="color:red">Prose that stays.</p>"#,
            r#"<script>window.alert("no")</script>"#,
            r#"<style>p { color: red }</style>"#,
            r#"<iframe src="https://elsewhere.example/"></iframe>"#,
            r#"<p>More prose, so the parse is not judged empty on length alone.</p>"#,
        )]);
        let book = parse(&bytes, "x.epub").expect("parses");
        let html = &book.chapters[0].html;
        assert!(html.contains("Prose that stays."));
        for forbidden in ["<script", "<style", "onclick", "iframe", "steal", "alert"] {
            assert!(!html.contains(forbidden), "{html}");
        }
    }

    #[test]
    fn a_link_to_another_document_becomes_a_chapter_reference() {
        let bytes = minimal(&[
            r##"<p>See <a href="c1.xhtml#later">the second part</a> of this book.</p>
               <p>And <a href="#here">a point inside this one</a>, with an
               <span id="here">anchor</span>.</p>"##,
            r##"<p id="later">The second part, which is where that first link points.</p>"##,
        ]);
        let book = parse(&bytes, "x.epub").expect("parses");
        let first = &book.chapters[0].html;
        let second_id = &book.chapters[1].id;
        assert!(
            first.contains(&format!(r#"href="res:{second_id}#later""#)),
            "{first}"
        );
        assert!(first.contains(r##"href="#here""##), "{first}");
    }

    #[test]
    fn a_reference_out_of_the_book_is_dropped_but_its_text_is_kept() {
        let bytes = minimal(&[concat!(
            r#"<p><a href="https://example.com/somewhere">a word worth keeping</a></p>"#,
            r#"<p><img src="https://example.com/tracker.gif" alt="x"/>and prose after it.</p>"#,
            r#"<p>A little more prose, so the book is not judged empty.</p>"#,
        )]);
        let book = parse(&bytes, "x.epub").expect("parses");
        let html = &book.chapters[0].html;
        assert!(html.contains("a word worth keeping"));
        assert!(!html.contains("example.com"), "{html}");
        assert!(!html.contains("<img"), "{html}");
    }

    #[test]
    fn a_relative_reference_climbs_out_of_its_directory() {
        let opf = br#"<?xml version="1.0"?>
        <package xmlns="http://www.idpf.org/2007/opf" version="3.0">
          <metadata xmlns:dc="http://purl.org/dc/elements/1.1/"><dc:title>P</dc:title></metadata>
          <manifest>
            <item id="a" href="../text/ch%201.xhtml" media-type="application/xhtml+xml"/>
            <item id="i" href="../art/plate.png" media-type="image/png"/>
          </manifest>
          <spine><itemref idref="a"/></spine>
        </package>"#;
        let body = page(
            r#"<p>A plate, from a directory above.</p><img src="../art/plate.png" alt="plate"/>"#,
        );
        let bytes = epub(&[
            (
                "META-INF/container.xml",
                &container("OEBPS/pkg/content.opf"),
            ),
            ("OEBPS/pkg/content.opf", opf),
            ("OEBPS/text/ch 1.xhtml", &body),
            ("OEBPS/art/plate.png", b"\x89PNG\r\n\x1a\n"),
        ]);
        let book = parse(&bytes, "p.epub").expect("parses");
        assert_eq!(book.chapters.len(), 1);
        assert_eq!(book.resources.len(), 1);
        assert!(
            book.chapters[0]
                .html
                .contains(&format!("res:{}", book.resources[0].name)),
            "{}",
            book.chapters[0].html
        );
    }

    #[test]
    fn an_epub_three_nav_document_supplies_the_contents() {
        let opf = br#"<?xml version="1.0"?>
        <package xmlns="http://www.idpf.org/2007/opf" version="3.0">
          <metadata xmlns:dc="http://purl.org/dc/elements/1.1/"><dc:title>N</dc:title></metadata>
          <manifest>
            <item id="nav" href="nav.xhtml" media-type="application/xhtml+xml" properties="nav"/>
            <item id="a" href="a.xhtml" media-type="application/xhtml+xml"/>
            <item id="b" href="b.xhtml" media-type="application/xhtml+xml"/>
          </manifest>
          <spine><itemref idref="a"/><itemref idref="b"/></spine>
        </package>"#;
        let nav = br#"<html xmlns:epub="http://www.idpf.org/2007/ops"><body>
          <nav epub:type="toc"><ol>
            <li><a href="a.xhtml">The First Part</a>
              <ol><li><a href="a.xhtml#two">A Subsection</a></li></ol></li>
            <li><a href="b.xhtml">The Second Part</a></li>
          </ol></nav></body></html>"#;
        let bytes = epub(&[
            ("META-INF/container.xml", &container("content.opf")),
            ("content.opf", opf),
            ("nav.xhtml", nav),
            ("a.xhtml", &page(r#"<p>One.</p><p id="two">Two.</p>"#)),
            ("b.xhtml", &page("<p>Three.</p>")),
        ]);
        let book = parse(&bytes, "n.epub").expect("parses");
        assert_eq!(book.toc.len(), 2);
        assert_eq!(book.toc[0].title, "The First Part");
        assert_eq!(book.toc[0].chapter, 0);
        assert_eq!(book.toc[0].children.len(), 1);
        assert_eq!(book.toc[0].children[0].anchor.as_deref(), Some("two"));
        assert_eq!(book.toc[1].chapter, 1);
        // The nav document is not in the spine, so it is not a chapter.
        assert_eq!(book.chapters.len(), 2);
    }

    #[test]
    fn a_contents_entry_pointing_nowhere_promotes_its_children() {
        let opf = br#"<?xml version="1.0"?>
        <package xmlns="http://www.idpf.org/2007/opf" version="3.0">
          <metadata xmlns:dc="http://purl.org/dc/elements/1.1/"><dc:title>N</dc:title></metadata>
          <manifest>
            <item id="nav" href="nav.xhtml" media-type="application/xhtml+xml" properties="nav"/>
            <item id="a" href="a.xhtml" media-type="application/xhtml+xml"/>
          </manifest>
          <spine><itemref idref="a"/></spine>
        </package>"#;
        let nav = br#"<html><body><nav><ol>
            <li><a href="gone.xhtml">Part One</a>
              <ol><li><a href="a.xhtml">A Chapter That Exists</a></li></ol></li>
          </ol></nav></body></html>"#;
        let bytes = epub(&[
            ("META-INF/container.xml", &container("content.opf")),
            ("content.opf", opf),
            ("nav.xhtml", nav),
            ("a.xhtml", &page("<p>Prose.</p>")),
        ]);
        let book = parse(&bytes, "n.epub").expect("parses");
        assert_eq!(book.toc.len(), 1);
        assert_eq!(book.toc[0].title, "A Chapter That Exists");
    }

    #[test]
    fn an_encrypted_book_is_refused_before_it_is_read() {
        let encryption = br#"<encryption xmlns="urn:oasis:names:tc:opendocument:xmlns:container">
          <EncryptedData xmlns="http://www.w3.org/2001/04/xmlenc#">
            <EncryptionMethod Algorithm="http://www.w3.org/2001/04/xmlenc#aes128-cbc"/>
          </EncryptedData></encryption>"#;
        let bytes = epub(&[
            ("META-INF/container.xml", &container("content.opf")),
            ("META-INF/encryption.xml", encryption),
            ("content.opf", b"<package/>"),
        ]);
        assert!(matches!(parse(&bytes, "x.epub"), Err(Error::Drm)));
    }

    #[test]
    fn obfuscated_fonts_are_not_drm() {
        let encryption = br#"<encryption xmlns="urn:oasis:names:tc:opendocument:xmlns:container">
          <EncryptedData><EncryptionMethod
            Algorithm="http://www.idpf.org/2008/embedding"/></EncryptedData></encryption>"#;
        let opf = br#"<package xmlns="http://www.idpf.org/2007/opf">
          <metadata xmlns:dc="http://purl.org/dc/elements/1.1/"><dc:title>F</dc:title></metadata>
          <manifest><item id="a" href="a.xhtml" media-type="application/xhtml+xml"/></manifest>
          <spine><itemref idref="a"/></spine></package>"#;
        let bytes = epub(&[
            ("META-INF/container.xml", &container("content.opf")),
            ("META-INF/encryption.xml", encryption),
            ("content.opf", opf),
            (
                "a.xhtml",
                &page("<p>Set in a font we cannot unscramble.</p>"),
            ),
        ]);
        let book = parse(&bytes, "f.epub").expect("readable despite obfuscated fonts");
        assert_eq!(book.chapters.len(), 1);
    }

    #[test]
    fn adobe_rights_are_drm() {
        let bytes = epub(&[
            ("META-INF/container.xml", &container("content.opf")),
            ("META-INF/rights.xml", b"<rights/>"),
            ("content.opf", b"<package/>"),
        ]);
        assert!(matches!(parse(&bytes, "x.epub"), Err(Error::Drm)));
    }

    #[test]
    fn a_windows_1251_document_round_trips() {
        let opf = br#"<package xmlns="http://www.idpf.org/2007/opf">
          <metadata xmlns:dc="http://purl.org/dc/elements/1.1/"><dc:title>K</dc:title></metadata>
          <manifest><item id="a" href="a.xhtml" media-type="application/xhtml+xml"/></manifest>
          <spine><itemref idref="a"/></spine></package>"#;
        let (encoded, _, _) = encoding_rs::WINDOWS_1251.encode(
            r#"<?xml version="1.0" encoding="windows-1251"?><html><body>
               <p>Тьмы низких истин мне дороже нас возвышающий обман.</p>
               </body></html>"#,
        );
        let bytes = epub(&[
            ("META-INF/container.xml", &container("content.opf")),
            ("content.opf", opf),
            ("a.xhtml", &encoded),
        ]);
        let book = parse(&bytes, "k.epub").expect("parses");
        assert!(
            book.chapters[0].html.contains("возвышающий"),
            "{}",
            book.chapters[0].html
        );
    }

    #[test]
    fn a_document_with_no_body_element_is_still_read() {
        let opf = br#"<package xmlns="http://www.idpf.org/2007/opf">
          <metadata xmlns:dc="http://purl.org/dc/elements/1.1/"><dc:title>B</dc:title></metadata>
          <manifest><item id="a" href="a.xhtml" media-type="application/xhtml+xml"/></manifest>
          <spine><itemref idref="a"/></spine></package>"#;
        let bytes = epub(&[
            ("META-INF/container.xml", &container("content.opf")),
            ("content.opf", opf),
            (
                "a.xhtml",
                b"<p>A fragment with no document around it at all, only prose.</p>",
            ),
        ]);
        let book = parse(&bytes, "b.epub").expect("parses");
        assert!(book.chapters[0].html.contains("only prose"));
    }

    #[test]
    fn a_creator_who_is_not_the_author_is_not_listed_as_one() {
        let opf = br#"<package xmlns="http://www.idpf.org/2007/opf"
            xmlns:opf="http://www.idpf.org/2007/opf">
          <metadata xmlns:dc="http://purl.org/dc/elements/1.1/">
            <dc:title>Rendered</dc:title>
            <dc:creator opf:role="aut">The Author</dc:creator>
            <dc:creator opf:role="trl">The Translator</dc:creator>
          </metadata>
          <manifest><item id="a" href="a.xhtml" media-type="application/xhtml+xml"/></manifest>
          <spine><itemref idref="a"/></spine></package>"#;
        let bytes = epub(&[
            ("META-INF/container.xml", &container("content.opf")),
            ("content.opf", opf),
            ("a.xhtml", &page("<p>Translated prose, at some length.</p>")),
        ]);
        let book = parse(&bytes, "r.epub").expect("parses");
        assert_eq!(book.meta.authors, vec!["The Author".to_string()]);
    }

    #[test]
    fn nothing_readable_in_the_container_is_an_error_not_a_panic() {
        let bytes = epub(&[
            ("META-INF/container.xml", &container("content.opf")),
            (
                "content.opf",
                br#"<package xmlns="http://www.idpf.org/2007/opf">
                    <manifest/><spine/></package>"#,
            ),
        ]);
        assert!(matches!(
            parse(&bytes, "x.epub"),
            Err(Error::Malformed { format: "EPUB", .. })
        ));
    }

    #[test]
    fn rubbish_is_an_error_not_a_panic() {
        for bytes in [
            b"not a zip at all".to_vec(),
            Vec::new(),
            ALICE[..ALICE.len() / 3].to_vec(),
            b"PK\x03\x04".to_vec(),
        ] {
            match parse(&bytes, "x.epub") {
                Ok(book) => assert!(!book.chapters.is_empty()),
                Err(Error::Malformed { .. }) | Err(Error::Drm) => {}
                Err(other) => panic!("unexpected error {other}"),
            }
        }
    }

    #[test]
    fn a_path_climbing_out_of_the_container_is_clamped() {
        assert_eq!(join("OEBPS", "../../../etc/passwd"), "etc/passwd");
        assert_eq!(join("OEBPS/text", "../images/a.png"), "OEBPS/images/a.png");
        assert_eq!(join("OEBPS", "/absolute.xhtml"), "absolute.xhtml");
        assert_eq!(normalise("a/./b/../c"), "a/c");
    }

    #[test]
    fn names_are_unique_within_a_book() {
        let mut names = Names::default();
        assert_eq!(names.assign("a/ch.xhtml"), "ch.xhtml");
        assert_eq!(names.assign("b/ch.xhtml"), "2-ch.xhtml");
        assert_eq!(names.assign("c/ch.xhtml"), "3-ch.xhtml");
    }

    #[test]
    fn the_first_heading_names_the_chapter() {
        assert_eq!(
            first_heading("<div><h2><a id=\"x\"></a>Chapter I.<br>Down</h2></div>").as_deref(),
            Some("Chapter I. Down")
        );
        assert_eq!(first_heading("<p>no heading here</p>"), None);
        assert_eq!(first_heading("<h1>  </h1><h2>Later</h2>"), None);
    }

    #[test]
    fn the_declared_length_matches_the_visible_text() {
        let book = parse(ALICE, "alice.epub").expect("alice parses");
        let total: usize = book.chapters.iter().map(|c| text_length(&c.html)).sum();
        assert_eq!(total, book.char_count());
        assert!(book.char_count() > 100_000, "got {}", book.char_count());
    }
}
