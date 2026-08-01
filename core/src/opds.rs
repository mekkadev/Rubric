//! OPDS catalogue browsing.
//!
//! OPDS is Atom with a small vocabulary bolted on. A feed is a list of rows,
//! and a row is one of two things: a book, when it carries an acquisition
//! link, or another feed, when it carries a catalogue link. That is the whole
//! standard as far as a reading application is concerned, and it is what
//! Calibre, Standard Ebooks, Project Gutenberg and most public library systems
//! publish.
//!
//! Everything here is defensive. A catalogue is someone else's server and half
//! of them are hand-rolled, so a feed that stops in the middle of an entry
//! yields the entries it managed to close rather than an error, and a document
//! that is not a feed at all is the only thing that fails.

use percent_encoding::{AsciiSet, NON_ALPHANUMERIC};
use quick_xml::events::{BytesEnd, BytesStart, Event};
use quick_xml::{Reader, XmlVersion};
use serde::{Deserialize, Serialize};

use crate::model::Format;
use crate::{Error, Result};

/// Named in error messages, which read "this catalogue file is damaged: …".
const FORMAT: &str = "catalogue";

const XML: XmlVersion = XmlVersion::Implicit1_0;

/// The base of every acquisition relation. What follows it says what kind of
/// acquisition it is.
const ACQUISITION: &str = "http://opds-spec.org/acquisition";

/// Relations that lead somewhere other than the row's own destination: paging,
/// the feed itself, its ancestors, its cover art.
const EXCLUDED_RELS: [&str; 9] = [
    "self", "start", "up", "first", "last", "next", "previous", "prev", "search",
];

/// Characters that survive unescaped in a query value: RFC 3986's unreserved
/// set.
const QUERY: &AsciiSet = &NON_ALPHANUMERIC
    .remove(b'-')
    .remove(b'.')
    .remove(b'_')
    .remove(b'~');

/// What following a row leads to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum EntryKind {
    Catalogue,
    Book,
}

/// One row of a catalogue. Mirrors `CatalogueEntry` in `src/types.ts`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CatalogueEntry {
    pub kind: EntryKind,
    pub title: String,
    #[serde(default)]
    pub authors: Vec<String>,
    pub summary: Option<String>,
    /// Where following this row leads: a catalogue URL or a download URL.
    pub href: String,
    pub format: Option<Format>,
}

/// A parsed OPDS feed. Mirrors `Catalogue` in `src/types.ts`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Catalogue {
    pub title: String,
    pub url: String,
    /// Address that accepts a query, when the catalogue advertises one.
    pub search: Option<String>,
    #[serde(default)]
    pub entries: Vec<CatalogueEntry>,
    /// Paging, when the catalogue offers it.
    pub next: Option<String>,
}

/// Fetch and parse the feed at `url`.
///
/// When the feed points at an OpenSearch description document rather than
/// giving a template outright, that document is fetched too and its template
/// becomes [`Catalogue::search`]. Failing to reach it is not an error: the
/// catalogue is still browsable, only not searchable.
pub fn browse(url: &str) -> Result<Catalogue> {
    let (xml, address) = get(url)?;
    let parsed = parse_feed(&xml, &address)?;
    let mut catalogue = parsed.catalogue;
    if catalogue.search.is_none() {
        if let Some(description) = parsed.opensearch {
            if let Ok((document, address)) = get(&description) {
                catalogue.search = opensearch_template(&document, &address);
            }
        }
    }
    Ok(catalogue)
}

/// Run `query` against a search address taken from [`Catalogue::search`].
///
/// `url` is an OpenSearch template when the catalogue gave one; otherwise the
/// query is appended as an ordinary parameter.
pub fn search(url: &str, query: &str) -> Result<Catalogue> {
    let (xml, address) = get(&expand(url, query))?;
    let parsed = parse_feed(&xml, &address)?;
    let mut catalogue = parsed.catalogue;
    // A results page advertises the same search address as the feed it came
    // from. We are already holding the resolved template, so there is nothing
    // to fetch a second time.
    if catalogue.search.is_none() && parsed.opensearch.is_some() {
        catalogue.search = Some(url.to_string());
    }
    Ok(catalogue)
}

/// Parse a feed that has already been fetched. `url` is the feed's own
/// address, against which every relative href is resolved.
pub fn parse(xml: &str, url: &str) -> Result<Catalogue> {
    Ok(parse_feed(xml, url)?.catalogue)
}

// ---- fetching --------------------------------------------------------------

/// Fetch a document and return it with the address it finally came from.
///
/// This goes through [`crate::fetch`] so that the size cap, the redirect limit
/// and the user agent are decided in one place. A feed is XML, which detection
/// leaves alone, so the bytes come back untouched.
fn get(url: &str) -> Result<(String, String)> {
    let download = crate::fetch::download(url)?;
    Ok((decode(&download.bytes), download.final_url))
}

fn decode(bytes: &[u8]) -> String {
    if let Some((encoding, bom)) = encoding_rs::Encoding::for_bom(bytes) {
        return encoding
            .decode_without_bom_handling(&bytes[bom..])
            .0
            .into_owned();
    }
    if let Some(encoding) = declared_encoding(bytes) {
        return encoding.decode_without_bom_handling(bytes).0.into_owned();
    }
    String::from_utf8_lossy(bytes).into_owned()
}

/// The `encoding` of an XML declaration, when the document opens with one.
fn declared_encoding(bytes: &[u8]) -> Option<&'static encoding_rs::Encoding> {
    let head = String::from_utf8_lossy(&bytes[..bytes.len().min(256)]);
    let start = head.find("<?xml")?;
    let end = start + head[start..].find("?>")?;
    let declaration = &head[start..end];
    let value = declaration[declaration.find("encoding")?..]
        .split_once('=')?
        .1
        .trim_start();
    let quote = value.chars().next()?;
    if quote != '"' && quote != '\'' {
        return None;
    }
    let label = value[1..].split(quote).next()?;
    encoding_rs::Encoding::for_label(label.as_bytes())
}

// ---- parsing ---------------------------------------------------------------

struct Parsed {
    catalogue: Catalogue,
    /// Address of an OpenSearch description document, when the feed's search
    /// link points at one instead of giving a template.
    opensearch: Option<String>,
}

#[derive(Debug, Clone)]
struct Link {
    /// Raw `rel`, which may hold several space-separated relations.
    rel: String,
    mime: Option<String>,
    /// Already resolved against the feed's address.
    href: String,
}

#[derive(Default)]
struct Draft {
    title: String,
    authors: Vec<String>,
    summary: String,
    content: String,
    links: Vec<Link>,
}

enum Field {
    FeedTitle,
    Title,
    Summary,
    Content,
    Author,
}

/// Text being gathered from inside one element.
struct Capture {
    element: String,
    field: Field,
    text: String,
}

#[derive(Default)]
struct State {
    base: String,
    seen_feed: bool,
    feed_title: String,
    entries: Vec<CatalogueEntry>,
    next: Option<String>,
    search: Option<Link>,
    draft: Option<Draft>,
    in_author: bool,
    capture: Option<Capture>,
}

fn parse_feed(xml: &str, url: &str) -> Result<Parsed> {
    let mut state = State {
        base: url.to_string(),
        ..State::default()
    };
    let mut reader = xml_reader(xml);

    // A broken document is not an empty one: an error ends the loop and we
    // keep whatever was read before it.
    while let Ok(event) = reader.read_event() {
        match event {
            Event::Start(ref e) => on_open(e, false, &mut state),
            Event::Empty(ref e) => on_open(e, true, &mut state),
            Event::End(ref e) => on_close(&local_end(e), &mut state),
            Event::Text(ref t) => {
                if let (Some(capture), Ok(text)) = (state.capture.as_mut(), t.xml_content(XML)) {
                    capture.text.push_str(&text);
                }
            }
            Event::CData(ref c) => {
                if let (Some(capture), Ok(text)) = (state.capture.as_mut(), c.decode()) {
                    capture.text.push_str(&text);
                }
            }
            Event::GeneralRef(ref r) => {
                if let Some(capture) = state.capture.as_mut() {
                    capture.text.push_str(&reference_text(r));
                }
            }
            Event::Eof => break,
            _ => {}
        }
    }

    if !state.seen_feed {
        return Err(Error::malformed(FORMAT, "no feed in that document"));
    }

    let title = if state.feed_title.is_empty() {
        host_of(url).unwrap_or_else(|| "Catalogue".to_string())
    } else {
        state.feed_title
    };
    let (search, opensearch) = match state.search {
        Some(link) if is_opensearch_type(link.mime.as_deref()) => (None, Some(link.href)),
        Some(link) => (Some(link.href), None),
        None => (None, None),
    };

    Ok(Parsed {
        catalogue: Catalogue {
            title,
            url: url.to_string(),
            search,
            entries: state.entries,
            next: state.next,
        },
        opensearch,
    })
}

fn on_open(e: &BytesStart, empty: bool, state: &mut State) {
    // Inside a captured element the markup is content, not structure. The
    // space is what keeps `<p>one</p><p>two</p>` from reading as "onetwo".
    if let Some(capture) = state.capture.as_mut() {
        capture.text.push(' ');
        return;
    }

    let name = local(e);
    match name.as_str() {
        "feed" => state.seen_feed = true,
        "entry" if !empty => state.draft = Some(Draft::default()),
        "author" if !empty => state.in_author = true,
        "link" => {
            if let Some(link) = link_of(e, &state.base) {
                if let Some(draft) = state.draft.as_mut() {
                    draft.links.push(link);
                } else {
                    on_feed_link(link, &mut state.next, &mut state.search);
                }
            }
        }
        _ => {}
    }
    if empty {
        return;
    }

    let field = match name.as_str() {
        "title" if state.draft.is_some() => Field::Title,
        "title" if state.feed_title.is_empty() => Field::FeedTitle,
        "summary" if state.draft.is_some() => Field::Summary,
        "content" if state.draft.is_some() => Field::Content,
        "name" if state.in_author && state.draft.is_some() => Field::Author,
        _ => return,
    };
    state.capture = Some(Capture {
        element: name,
        field,
        text: String::new(),
    });
}

fn on_close(name: &str, state: &mut State) {
    if state.capture.as_ref().is_some_and(|c| c.element == name) {
        if let Some(capture) = state.capture.take() {
            finish_capture(capture, state);
        }
        return;
    }
    if state.capture.is_some() {
        return;
    }
    match name {
        "author" => state.in_author = false,
        "entry" => {
            if let Some(draft) = state.draft.take() {
                if let Some(entry) = draft.finish() {
                    state.entries.push(entry);
                }
            }
        }
        _ => {}
    }
}

fn finish_capture(capture: Capture, state: &mut State) {
    // A summary may arrive as escaped HTML, which is only markup once the XML
    // parser has decoded it. Stripping it here covers both spellings.
    let text = collapse(&crate::sanitize::text_of(&capture.text));
    let Some(draft) = state.draft.as_mut() else {
        if matches!(capture.field, Field::FeedTitle) {
            state.feed_title = text;
        }
        return;
    };
    match capture.field {
        Field::FeedTitle => state.feed_title = text,
        Field::Title => draft.title = text,
        Field::Summary => draft.summary = text,
        Field::Content => draft.content = text,
        Field::Author => {
            if !text.is_empty() {
                draft.authors.push(text);
            }
        }
    }
}

fn on_feed_link(link: Link, next: &mut Option<String>, search: &mut Option<Link>) {
    // Prefer a template we can use outright over a description document we
    // would have to fetch.
    let better_search = search.as_ref().is_none_or(|current| {
        is_opensearch_type(current.mime.as_deref()) && !is_opensearch_type(link.mime.as_deref())
    });
    for rel in link.rel.split_whitespace() {
        match rel.to_ascii_lowercase().as_str() {
            "next" if next.is_none() => *next = Some(link.href.clone()),
            "search" if better_search => *search = Some(link.clone()),
            _ => {}
        }
    }
}

impl Draft {
    fn finish(self) -> Option<CatalogueEntry> {
        let summary = if self.summary.is_empty() {
            self.content
        } else {
            self.summary
        };
        let summary = (!summary.is_empty()).then_some(summary);

        // The best acquisition link: freest relation first, then the format
        // that loses the least.
        let acquired = self
            .links
            .iter()
            .filter_map(|link| {
                if is_catalogue_type(link.mime.as_deref()) {
                    return None;
                }
                let rel = link
                    .rel
                    .split_whitespace()
                    .filter_map(acquisition_rank)
                    .min()?;
                let format = format_of(link.mime.as_deref(), &link.href);
                Some((rel, format_rank(format), link, format))
            })
            .min_by_key(|(rel, format, _, _)| (*rel, *format));

        let (kind, href, format) = match acquired {
            Some((_, _, link, format)) => (EntryKind::Book, link.href.clone(), format),
            None => {
                let link = self
                    .links
                    .iter()
                    .filter(|link| navigation_rank(link).is_some())
                    .min_by_key(|link| navigation_rank(link))?;
                (EntryKind::Catalogue, link.href.clone(), None)
            }
        };

        let title = if self.title.is_empty() {
            filename_of(&href).unwrap_or_else(|| "Untitled".to_string())
        } else {
            self.title
        };

        Some(CatalogueEntry {
            kind,
            title,
            authors: self.authors,
            summary,
            href,
            format,
        })
    }
}

// ---- relations, media types and formats ------------------------------------

/// How free an acquisition relation is, best first. `/sample` is absent on
/// purpose: a sample is not the book.
fn acquisition_rank(rel: &str) -> Option<u8> {
    let rel = rel.trim().to_ascii_lowercase();
    Some(match rel.strip_prefix(ACQUISITION)? {
        "/open-access" => 0,
        "" => 1,
        "/borrow" | "/subscribe" => 2,
        "/buy" => 3,
        _ => return None,
    })
}

/// How likely a link is to be the row's destination when the row is another
/// feed. `None` means the link leads somewhere else entirely.
fn navigation_rank(link: &Link) -> Option<u8> {
    if link.mime.as_deref().is_some_and(is_image_type) {
        return None;
    }
    let rels: Vec<String> = link
        .rel
        .split_whitespace()
        .map(|rel| rel.to_ascii_lowercase())
        .collect();
    let elsewhere = rels.iter().any(|rel| {
        EXCLUDED_RELS.contains(&rel.as_str())
            || rel.starts_with("http://opds-spec.org/image")
            || rel.starts_with("http://opds-spec.org/thumbnail")
            || rel.starts_with("http://opds-spec.org/cover")
    });
    if elsewhere {
        return None;
    }
    if is_catalogue_type(link.mime.as_deref()) {
        return Some(0);
    }
    if rels
        .iter()
        .any(|rel| rel == "subsection" || rel == "http://opds-spec.org/subsection")
    {
        return Some(1);
    }
    if rels.is_empty()
        || rels
            .iter()
            .any(|rel| rel == "alternate" || rel == "related")
    {
        return Some(2);
    }
    Some(3)
}

fn is_catalogue_type(mime: Option<&str>) -> bool {
    let Some(mime) = mime else { return false };
    let mime = mime.trim().to_ascii_lowercase();
    mime.starts_with("application/atom+xml") || mime.contains("opds-catalog")
}

fn is_opensearch_type(mime: Option<&str>) -> bool {
    mime.is_some_and(|mime| mime.to_ascii_lowercase().contains("opensearchdescription"))
}

fn is_image_type(mime: &str) -> bool {
    mime.trim().to_ascii_lowercase().starts_with("image/")
}

/// The format a link leads to: its media type, or failing that the extension
/// on its address.
fn format_of(mime: Option<&str>, href: &str) -> Option<Format> {
    if let Some(mime) = mime {
        let mime = mime
            .split(';')
            .next()
            .unwrap_or(mime)
            .trim()
            .to_ascii_lowercase();
        let format = match mime.as_str() {
            "application/epub+zip" => Some(Format::Epub),
            "application/x-fictionbook+xml" | "application/fb2+zip" | "text/fb2+xml" => {
                Some(Format::Fb2)
            }
            "application/x-mobi8-ebook" | "application/vnd.amazon.mobi8-ebook" => {
                Some(Format::Azw3)
            }
            "application/x-mobipocket-ebook" | "application/vnd.amazon.ebook" => Some(Format::Mobi),
            "application/pdf" => Some(Format::Pdf),
            "application/vnd.comicbook+zip" | "application/x-cbz" => Some(Format::Cbz),
            "text/plain" => Some(Format::Txt),
            "text/markdown" => Some(Format::Markdown),
            "text/html" | "application/xhtml+xml" => Some(Format::Html),
            _ => None,
        };
        if format.is_some() {
            return format;
        }
    }
    const KNOWN: [Format; 9] = [
        Format::Epub,
        Format::Fb2,
        Format::Azw3,
        Format::Mobi,
        Format::Pdf,
        Format::Cbz,
        Format::Txt,
        Format::Markdown,
        Format::Html,
    ];
    let extension = extension_of(href)?;
    KNOWN
        .into_iter()
        .find(|format| format.extensions().contains(&extension.as_str()))
}

/// Which download to offer when a book is published in several formats. Plain
/// text is last: nearly every catalogue offers it and it is the format that
/// loses the most.
fn format_rank(format: Option<Format>) -> u8 {
    match format {
        Some(Format::Epub) => 0,
        Some(Format::Fb2) => 1,
        Some(Format::Azw3) => 2,
        Some(Format::Mobi) => 3,
        Some(Format::Pdf) => 4,
        Some(Format::Cbz) => 5,
        Some(Format::Txt) => 6,
        Some(Format::Markdown) => 7,
        Some(Format::Html) => 8,
        Some(Format::Unknown) | None => 9,
    }
}

// ---- search templates ------------------------------------------------------

/// The best search template in an OpenSearch description document, resolved
/// against the address that document came from.
fn opensearch_template(xml: &str, base: &str) -> Option<String> {
    let mut reader = xml_reader(xml);
    let mut best: Option<(u8, String)> = None;
    while let Ok(event) = reader.read_event() {
        let element = match event {
            Event::Start(ref e) | Event::Empty(ref e) if local(e) == "url" => e,
            Event::Eof => break,
            _ => continue,
        };
        let attrs = attributes(element);
        let value = |name: &str| {
            attrs
                .iter()
                .find(|(key, _)| key == name)
                .map(|(_, value)| value.clone())
        };
        let Some(template) = value("template").and_then(|href| join(base, &href)) else {
            continue;
        };
        let mime = value("type").unwrap_or_default().to_ascii_lowercase();
        let rank = if mime.contains("opds-catalog") {
            0
        } else if mime.contains("atom") {
            1
        } else {
            2
        };
        if best.as_ref().is_none_or(|(current, _)| rank < *current) {
            best = Some((rank, template));
        }
    }
    best.map(|(_, template)| template)
}

/// Put `query` into a search address.
///
/// OpenSearch templates carry `{searchTerms}`, sometimes namespaced and
/// sometimes marked optional. Other placeholders — `{startIndex?}` and its
/// relatives — are dropped, which leaves the server its own defaults. An
/// address with no template at all gets the query appended.
fn expand(template: &str, query: &str) -> String {
    let encoded = percent_encoding::utf8_percent_encode(query.trim(), QUERY).to_string();
    let mut out = String::with_capacity(template.len() + encoded.len());
    let mut rest = template;
    let mut substituted = false;

    while let Some(open) = rest.find('{') {
        let Some(close) = rest[open..].find('}').map(|at| open + at) else {
            break;
        };
        out.push_str(&rest[..open]);
        let name = rest[open + 1..close].trim_end_matches('?');
        let name = name.rsplit(':').next().unwrap_or(name);
        if name.eq_ignore_ascii_case("searchterms") {
            out.push_str(&encoded);
            substituted = true;
        }
        rest = &rest[close + 1..];
    }
    out.push_str(rest);

    if substituted {
        return out;
    }
    if out.ends_with('=') || out.ends_with('&') || out.ends_with('?') {
        out.push_str(&encoded);
    } else if out.contains('?') {
        out.push_str("&q=");
        out.push_str(&encoded);
    } else {
        out.push_str("?q=");
        out.push_str(&encoded);
    }
    out
}

// ---- addresses -------------------------------------------------------------

/// Resolve a link against the feed it was found in. `None` for anything we do
/// not fetch: `mailto:`, `javascript:`, `data:`.
fn join(base: &str, href: &str) -> Option<String> {
    let href = href.trim();
    let href = href.split('#').next().unwrap_or(href);
    if href.is_empty() {
        return None;
    }
    if let Some(scheme) = scheme_of(href) {
        return match scheme.as_str() {
            "http" | "https" => Some(href.to_string()),
            _ => None,
        };
    }

    let (scheme, authority, base_path) = split(base)?;
    if let Some(rest) = href.strip_prefix("//") {
        return Some(format!("{scheme}://{rest}"));
    }
    let (path, query) = match href.split_once('?') {
        Some((path, query)) => (path, Some(query)),
        None => (href, None),
    };
    let resolved = if path.starts_with('/') {
        normalise(path)
    } else {
        let directory = &base_path[..=base_path.rfind('/').unwrap_or(0)];
        normalise(&format!("{directory}{path}"))
    };
    Some(match query {
        Some(query) => format!("{scheme}://{authority}{resolved}?{query}"),
        None => format!("{scheme}://{authority}{resolved}"),
    })
}

/// Scheme, authority and path of an `http`/`https` address. The path excludes
/// any query or fragment.
fn split(url: &str) -> Option<(String, String, String)> {
    let (scheme, rest) = url.trim().split_once("://")?;
    let scheme = scheme.to_ascii_lowercase();
    if scheme != "http" && scheme != "https" {
        return None;
    }
    let end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let authority = &rest[..end];
    if authority.is_empty() {
        return None;
    }
    let path = rest[end..].split(['?', '#']).next().unwrap_or("/");
    let path = if path.is_empty() { "/" } else { path };
    Some((scheme, authority.to_string(), path.to_string()))
}

fn host_of(url: &str) -> Option<String> {
    let (_, authority, _) = split(url)?;
    let host = authority.rsplit('@').next().unwrap_or(&authority);
    Some(host.trim_start_matches("www.").to_string())
}

fn normalise(path: &str) -> String {
    let trailing = path.ends_with('/');
    let mut segments: Vec<&str> = Vec::new();
    for segment in path.split('/') {
        match segment {
            "" | "." => {}
            ".." => {
                segments.pop();
            }
            other => segments.push(other),
        }
    }
    let mut out = String::from("/");
    out.push_str(&segments.join("/"));
    if trailing && !segments.is_empty() {
        out.push('/');
    }
    out
}

/// The scheme of an absolute reference, if it has one. `alice.epub:2` is not a
/// scheme, so the run before the colon must look like one.
fn scheme_of(href: &str) -> Option<String> {
    let head = &href[..href.find(':')?];
    let mut chars = head.chars();
    if !chars.next()?.is_ascii_alphabetic() {
        return None;
    }
    if !chars.all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.')) {
        return None;
    }
    Some(head.to_ascii_lowercase())
}

fn extension_of(href: &str) -> Option<String> {
    let path = href.split(['?', '#']).next().unwrap_or(href);
    let file = path.rsplit('/').next().unwrap_or(path);
    let (stem, extension) = file.rsplit_once('.')?;
    if stem.is_empty() || extension.is_empty() || extension.len() > 8 {
        return None;
    }
    if !extension.chars().all(|c| c.is_ascii_alphanumeric()) {
        return None;
    }
    Some(extension.to_ascii_lowercase())
}

/// Last non-empty path segment, used as a title for a row that has none.
fn filename_of(href: &str) -> Option<String> {
    let path = href.split(['?', '#']).next().unwrap_or(href);
    let name = path.rsplit('/').find(|segment| !segment.is_empty())?;
    Some(
        percent_encoding::percent_decode_str(name)
            .decode_utf8_lossy()
            .into_owned(),
    )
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

fn link_of(e: &BytesStart, base: &str) -> Option<Link> {
    let attrs = attributes(e);
    let value = |name: &str| {
        attrs
            .iter()
            .find(|(key, _)| key == name)
            .map(|(_, value)| value.clone())
    };
    let href = join(base, &value("href")?)?;
    Some(Link {
        rel: value("rel").unwrap_or_default(),
        mime: value("type"),
        href,
    })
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

fn collapse(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for word in text.split_whitespace() {
        if !out.is_empty() {
            out.push(' ');
        }
        out.push_str(word);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// calibre's content server: several formats of one book in one entry,
    /// covers linked alongside them, and a search link that points at an
    /// OpenSearch document rather than giving a template.
    const CALIBRE: &str = r#"<?xml version='1.0' encoding='utf-8'?>
<feed xmlns="http://www.w3.org/2005/Atom" xmlns:dc="http://purl.org/dc/terms/" xmlns:opds="http://opds-spec.org/2010/catalog">
  <title>calibre library</title>
  <id>urn:uuid:8b1f1d9c-0000-4000-8000-000000000000</id>
  <updated>2026-02-11T09:14:00+00:00</updated>
  <link rel="self" href="/opds/navcatalog/4f6c64657374" type="application/atom+xml"/>
  <link rel="search" title="Search" type="application/opensearchdescription+xml" href="/opds/search/"/>
  <link rel="next" href="/opds/navcatalog/4f6c64657374?offset=25" type="application/atom+xml"/>
  <entry>
    <title>Persuasion</title>
    <id>urn:uuid:105</id>
    <author><name>Jane Austen</name></author>
    <updated>2026-01-04T11:00:00+00:00</updated>
    <content type="text">SUMMARY: Anne Elliot meets Captain Wentworth again.</content>
    <link rel="http://opds-spec.org/acquisition" type="application/epub+zip" href="/get/EPUB/105/library"/>
    <link rel="http://opds-spec.org/acquisition" type="application/x-mobipocket-ebook" href="/get/MOBI/105/library"/>
    <link rel="http://opds-spec.org/image" type="image/jpeg" href="/get/cover/105/library"/>
    <link rel="http://opds-spec.org/image/thumbnail" type="image/jpeg" href="/get/thumb/105/library"/>
  </entry>
  <entry>
    <title>The Voyage Out</title>
    <id>urn:uuid:106</id>
    <author><name>Virginia Woolf</name></author>
    <link rel="http://opds-spec.org/acquisition" type="application/pdf" href="/get/PDF/106/library"/>
  </entry>
</feed>
"#;

    /// Standard Ebooks: open-access acquisition, a search template given
    /// outright, and two epub builds of which only one is the plain edition.
    const STANDARD_EBOOKS: &str = r#"<?xml version="1.0" encoding="utf-8"?>
<feed xmlns="http://www.w3.org/2005/Atom" xmlns:dc="http://purl.org/dc/elements/1.1/">
  <id>https://standardebooks.org/feeds/opds/all</id>
  <title>Standard Ebooks - All Ebooks</title>
  <updated>2026-07-30T00:00:00Z</updated>
  <link href="/feeds/opds/all" rel="self" type="application/atom+xml;profile=opds-catalog;kind=acquisition"/>
  <link href="/feeds/opds/search?query={searchTerms}" rel="search" type="application/atom+xml;profile=opds-catalog;kind=acquisition"/>
  <entry>
    <id>https://standardebooks.org/ebooks/h-g-wells/the-time-machine</id>
    <title>The Time Machine</title>
    <author>
      <name>H. G. Wells</name>
      <uri>https://standardebooks.org/ebooks/h-g-wells</uri>
    </author>
    <summary>A scientist travels to the year 802,701.</summary>
    <content type="xhtml">
      <div xmlns="http://www.w3.org/1999/xhtml">
        <p>A scientist builds a machine.</p>
        <p>He travels to the year 802,701.</p>
      </div>
    </content>
    <link href="/images/covers/h-g-wells_the-time-machine-cover.jpg" rel="http://opds-spec.org/image" type="image/jpeg"/>
    <link href="/ebooks/h-g-wells/the-time-machine/downloads/h-g-wells_the-time-machine.epub" rel="http://opds-spec.org/acquisition/open-access" type="application/epub+zip"/>
    <link href="/ebooks/h-g-wells/the-time-machine/downloads/h-g-wells_the-time-machine_advanced.epub" rel="http://opds-spec.org/acquisition/open-access" type="application/epub+zip" title="Advanced epub"/>
    <link href="/ebooks/h-g-wells/the-time-machine" rel="alternate" type="text/html"/>
  </entry>
  <entry>
    <id>https://standardebooks.org/ebooks/anonymous/beowulf</id>
    <title>Beowulf</title>
    <author><name>Anonymous</name></author>
    <author><name>Francis Barton Gummere</name></author>
    <summary>&lt;p&gt;A hero fights a monster, its mother, and a dragon.&lt;/p&gt;</summary>
    <link href="downloads/beowulf.epub" rel="http://opds-spec.org/acquisition/open-access" type="application/epub+zip"/>
    <link href="downloads/beowulf_sample.epub" rel="http://opds-spec.org/acquisition/sample" type="application/epub+zip"/>
  </entry>
</feed>
"#;

    /// A navigation feed: every row leads to another feed, none to a file.
    const NAVIGATION: &str = r#"<?xml version="1.0" encoding="utf-8"?>
<feed xmlns="http://www.w3.org/2005/Atom">
  <id>https://standardebooks.org/feeds/opds</id>
  <title>Standard Ebooks</title>
  <link href="/feeds/opds" rel="self" type="application/atom+xml;profile=opds-catalog;kind=navigation"/>
  <entry>
    <title>All Ebooks</title>
    <id>https://standardebooks.org/feeds/opds/all</id>
    <content type="text">All Standard Ebooks, most recently released first.</content>
    <link href="/feeds/opds/all" rel="subsection" type="application/atom+xml;profile=opds-catalog;kind=acquisition"/>
  </entry>
  <entry>
    <title>By Author</title>
    <id>https://standardebooks.org/feeds/opds/authors</id>
    <link href="/feeds/opds/authors" rel="subsection" type="application/atom+xml;profile=opds-catalog;kind=navigation"/>
  </entry>
  <entry>
    <title>A row that leads nowhere</title>
    <id>urn:uuid:none</id>
  </entry>
</feed>
"#;

    /// A bare ampersand, a `link` element left open, a final entry cut off in
    /// the middle and no closing feed tag. Servers really do emit this when
    /// they time out partway through writing a response.
    const MALFORMED: &str = r#"<?xml version="1.0"?>
<feed xmlns="http://www.w3.org/2005/Atom">
  <title>Rare &amp; Damaged</title>
  <entry>
    <title>Salt &amp; Silver</title>
    <author><name>Nobody</name></author>
    <link rel="http://opds-spec.org/acquisition" href="/get/1.epub" type="application/epub+zip"/>
  </entry>
  <entry>
    <title>A record with a bare & in it</title>
    <link rel="http://opds-spec.org/acquisition" href="/get/2.epub" type="application/epub+zip">
  </entry>
  <entry>
    <title>Cut off in the mi"#;

    const OPENSEARCH: &str = r#"<?xml version='1.0' encoding='utf-8'?>
<OpenSearchDescription xmlns="http://a9.com/-/spec/opensearch/1.1/">
  <ShortName>calibre library</ShortName>
  <Description>Search the calibre library</Description>
  <Url type="text/html" template="/browse/search?query={searchTerms}"/>
  <Url type="application/atom+xml" template="/opds/search/{searchTerms}"/>
</OpenSearchDescription>
"#;

    fn calibre() -> Catalogue {
        parse(
            CALIBRE,
            "https://library.invalid/opds/navcatalog/4f6c64657374",
        )
        .expect("the calibre feed parses")
    }

    #[test]
    fn a_calibre_feed_yields_books_with_the_best_format() {
        let catalogue = calibre();
        assert_eq!(catalogue.title, "calibre library");
        assert_eq!(catalogue.entries.len(), 2);

        let first = &catalogue.entries[0];
        assert_eq!(first.kind, EntryKind::Book);
        assert_eq!(first.title, "Persuasion");
        assert_eq!(first.authors, ["Jane Austen"]);
        assert_eq!(first.format, Some(Format::Epub));
        assert_eq!(first.href, "https://library.invalid/get/EPUB/105/library");
        assert_eq!(
            first.summary.as_deref(),
            Some("SUMMARY: Anne Elliot meets Captain Wentworth again.")
        );

        assert_eq!(catalogue.entries[1].format, Some(Format::Pdf));
    }

    #[test]
    fn paging_and_search_come_off_the_feed_not_the_entries() {
        let catalogue = calibre();
        assert_eq!(
            catalogue.next.as_deref(),
            Some("https://library.invalid/opds/navcatalog/4f6c64657374?offset=25")
        );
        // The search link is a description document, which parsing alone
        // cannot follow — resolving it is `browse`'s job.
        assert_eq!(catalogue.search, None);
    }

    #[test]
    fn covers_and_thumbnails_are_never_a_destination() {
        for entry in calibre().entries {
            assert!(!entry.href.contains("cover"), "{}", entry.href);
            assert!(!entry.href.contains("thumb"), "{}", entry.href);
        }
    }

    #[test]
    fn a_standard_ebooks_feed_reads_as_open_access_books() {
        let catalogue = parse(STANDARD_EBOOKS, "https://standardebooks.org/feeds/opds/all")
            .expect("the Standard Ebooks feed parses");
        assert_eq!(catalogue.title, "Standard Ebooks - All Ebooks");
        assert_eq!(
            catalogue.search.as_deref(),
            Some("https://standardebooks.org/feeds/opds/search?query={searchTerms}")
        );
        assert_eq!(catalogue.entries.len(), 2);

        let wells = &catalogue.entries[0];
        assert_eq!(wells.kind, EntryKind::Book);
        assert_eq!(wells.format, Some(Format::Epub));
        assert_eq!(
            wells.href,
            "https://standardebooks.org/ebooks/h-g-wells/the-time-machine/downloads/h-g-wells_the-time-machine.epub"
        );
        assert_eq!(
            wells.summary.as_deref(),
            Some("A scientist travels to the year 802,701.")
        );

        let beowulf = &catalogue.entries[1];
        assert_eq!(beowulf.authors, ["Anonymous", "Francis Barton Gummere"]);
        // Relative to the feed's own directory, not to its host.
        assert_eq!(
            beowulf.href,
            "https://standardebooks.org/feeds/opds/downloads/beowulf.epub"
        );
        // Escaped markup in a summary is still markup once it is decoded.
        assert_eq!(
            beowulf.summary.as_deref(),
            Some("A hero fights a monster, its mother, and a dragon.")
        );
    }

    #[test]
    fn a_sample_is_never_offered_as_the_book() {
        let catalogue = parse(STANDARD_EBOOKS, "https://standardebooks.org/feeds/opds/all")
            .expect("the Standard Ebooks feed parses");
        for entry in catalogue.entries {
            assert!(!entry.href.contains("sample"), "{}", entry.href);
        }
    }

    #[test]
    fn xhtml_content_becomes_prose_when_there_is_no_summary() {
        let feed = STANDARD_EBOOKS.replace(
            "<summary>A scientist travels to the year 802,701.</summary>",
            "",
        );
        let catalogue =
            parse(&feed, "https://standardebooks.org/feeds/opds/all").expect("the feed parses");
        assert_eq!(
            catalogue.entries[0].summary.as_deref(),
            Some("A scientist builds a machine. He travels to the year 802,701.")
        );
    }

    #[test]
    fn a_navigation_feed_is_all_catalogues() {
        let catalogue = parse(NAVIGATION, "https://standardebooks.org/feeds/opds")
            .expect("the navigation feed parses");
        // The third entry links nothing, so it is not a row.
        assert_eq!(catalogue.entries.len(), 2);
        for entry in &catalogue.entries {
            assert_eq!(entry.kind, EntryKind::Catalogue);
            assert_eq!(entry.format, None);
        }
        assert_eq!(catalogue.entries[0].title, "All Ebooks");
        assert_eq!(
            catalogue.entries[0].href,
            "https://standardebooks.org/feeds/opds/all"
        );
        assert_eq!(
            catalogue.entries[0].summary.as_deref(),
            Some("All Standard Ebooks, most recently released first.")
        );
        assert_eq!(catalogue.entries[1].summary, None);
        assert_eq!(catalogue.search, None);
        assert_eq!(catalogue.next, None);
    }

    #[test]
    fn a_malformed_feed_yields_what_survived_and_does_not_panic() {
        let catalogue =
            parse(MALFORMED, "https://library.invalid/opds").expect("a feed element was there");
        assert_eq!(catalogue.title, "Rare & Damaged");
        // The two entries that closed are rows; the one cut off mid-title is
        // not offered as a half-written book.
        assert_eq!(catalogue.entries.len(), 2);
        assert_eq!(catalogue.entries[0].title, "Salt & Silver");
        assert_eq!(
            catalogue.entries[0].href,
            "https://library.invalid/get/1.epub"
        );
        assert_eq!(
            catalogue.entries[1].href,
            "https://library.invalid/get/2.epub"
        );
    }

    #[test]
    fn every_truncation_of_a_feed_parses_or_fails_without_panicking() {
        for feed in [CALIBRE, STANDARD_EBOOKS, NAVIGATION, MALFORMED] {
            for cut in 0..feed.len() {
                if feed.is_char_boundary(cut) {
                    let _ = parse(&feed[..cut], "https://library.invalid/opds");
                }
            }
        }
    }

    #[test]
    fn a_document_that_is_not_a_feed_is_an_error() {
        assert!(parse("<html><body>Not found</body></html>", "https://x.invalid/").is_err());
        assert!(parse("", "https://x.invalid/").is_err());
        assert!(parse("\u{0}\u{1}\u{2}", "https://x.invalid/").is_err());
    }

    #[test]
    fn a_feed_without_a_title_is_named_after_its_host() {
        let catalogue = parse(
            "<feed xmlns=\"http://www.w3.org/2005/Atom\"></feed>",
            "https://www.library.invalid/opds",
        )
        .expect("an empty feed is still a feed");
        assert_eq!(catalogue.title, "library.invalid");
        assert!(catalogue.entries.is_empty());
    }

    #[test]
    fn an_opensearch_document_gives_the_atom_template() {
        assert_eq!(
            opensearch_template(OPENSEARCH, "https://library.invalid/opds/search/"),
            Some("https://library.invalid/opds/search/{searchTerms}".to_string())
        );
        assert_eq!(
            opensearch_template("<nothing/>", "https://x.invalid/"),
            None
        );
    }

    #[test]
    fn templates_take_the_query_where_it_is_marked() {
        assert_eq!(
            expand("https://x.invalid/s?query={searchTerms}", "time machine"),
            "https://x.invalid/s?query=time%20machine"
        );
        assert_eq!(
            expand("https://x.invalid/s/{atom:searchTerms}", "Woolf"),
            "https://x.invalid/s/Woolf"
        );
        assert_eq!(
            expand(
                "https://x.invalid/s?q={searchTerms}&start={startIndex?}",
                "Woolf"
            ),
            "https://x.invalid/s?q=Woolf&start="
        );
    }

    #[test]
    fn an_address_with_no_template_gets_the_query_appended() {
        assert_eq!(
            expand("https://x.invalid/search", "Anne Elliot"),
            "https://x.invalid/search?q=Anne%20Elliot"
        );
        assert_eq!(
            expand("https://x.invalid/search?query=", "Beowulf"),
            "https://x.invalid/search?query=Beowulf"
        );
        assert_eq!(
            expand("https://x.invalid/search?lang=en", "Beowulf"),
            "https://x.invalid/search?lang=en&q=Beowulf"
        );
    }

    #[test]
    fn queries_are_escaped() {
        assert_eq!(
            expand("https://x.invalid/s?q={searchTerms}", "a&b=c/d?e"),
            "https://x.invalid/s?q=a%26b%3Dc%2Fd%3Fe"
        );
        assert_eq!(
            expand("https://x.invalid/s?q={searchTerms}", "Тургенев"),
            "https://x.invalid/s?q=%D0%A2%D1%83%D1%80%D0%B3%D0%B5%D0%BD%D0%B5%D0%B2"
        );
    }

    #[test]
    fn hrefs_resolve_against_the_feeds_own_address() {
        let base = "https://library.invalid/opds/nav/one?offset=25";
        assert_eq!(
            join(base, "two"),
            Some("https://library.invalid/opds/nav/two".to_string())
        );
        assert_eq!(
            join(base, "/get/1.epub"),
            Some("https://library.invalid/get/1.epub".to_string())
        );
        assert_eq!(
            join(base, "../all?page=2"),
            Some("https://library.invalid/opds/all?page=2".to_string())
        );
        assert_eq!(
            join(base, "//other.invalid/feed"),
            Some("https://other.invalid/feed".to_string())
        );
        assert_eq!(
            join(base, "https://other.invalid/feed"),
            Some("https://other.invalid/feed".to_string())
        );
        assert_eq!(join(base, "mailto:librarian@library.invalid"), None);
        assert_eq!(join(base, "  "), None);
    }

    #[test]
    fn a_media_type_names_the_format_and_an_extension_covers_for_it() {
        assert_eq!(
            format_of(Some("application/epub+zip"), "/get/1"),
            Some(Format::Epub)
        );
        assert_eq!(
            format_of(Some("application/octet-stream"), "/get/1.pdf"),
            Some(Format::Pdf)
        );
        assert_eq!(format_of(None, "/get/1.azw3"), Some(Format::Azw3));
        assert_eq!(format_of(None, "/get/1"), None);
    }

    #[test]
    fn a_catalogue_serialises_under_the_names_the_interface_expects() {
        let json = serde_json::to_value(calibre()).expect("a catalogue serialises");
        assert_eq!(json["title"], "calibre library");
        assert_eq!(json["entries"][0]["kind"], "book");
        assert_eq!(json["entries"][0]["format"], "epub");
        assert_eq!(json["entries"][0]["authors"][0], "Jane Austen");
        assert!(json["search"].is_null());

        let navigation = parse(NAVIGATION, "https://standardebooks.org/feeds/opds")
            .expect("the navigation feed parses");
        let json = serde_json::to_value(navigation).expect("a catalogue serialises");
        assert_eq!(json["entries"][0]["kind"], "catalogue");
        assert!(json["entries"][0]["format"].is_null());
        assert!(json["entries"][1]["summary"].is_null());
    }
}
