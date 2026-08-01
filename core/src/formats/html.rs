//! HTML parsing.
//!
//! A single saved web page or a chapter file. Strip navigation, scripts and
//! styling down to the article body.
//!
//! See the contract in [`super`] — it is binding, not advisory.

use crate::model::{BookMeta, Chapter, Format, ParsedBook, TocEntry};
use crate::sanitize;
use crate::{Error, Result};

const FORMAT: &str = "HTML";

/// Elements discarded with everything inside them. Page furniture, not prose:
/// a saved page carries its site's navigation, and none of it is the book.
#[rustfmt::skip]
const FURNITURE: [&str; 16] = [
    "nav", "header", "footer", "aside", "script", "style", "noscript", "iframe", "form",
    "template", "dialog", "svg", "select", "textarea", "button", "map",
];

/// Elements whose content is text, not markup, and must not be scanned for
/// tags: `if (a < b)` inside a script is not the start of an element.
const RAW_TEXT: [&str; 4] = ["script", "style", "textarea", "title"];

#[rustfmt::skip]
const VOID: [&str; 14] = [
    "area", "base", "br", "col", "embed", "hr", "img", "input", "link", "meta", "param",
    "source", "track", "wbr",
];

/// Parse a HTML file into the normalised model.
///
/// `source_name` is the original filename or the last path segment of the URL;
/// use it only as a fallback title.
pub fn parse(bytes: &[u8], source_name: &str) -> Result<ParsedBook> {
    let text = decode(bytes);
    let tags = tags(&text);
    let mut meta = read_meta(&text, &tags);

    // An article or a main is the author saying where the prose is; believe it
    // before falling back to the whole body.
    let (from, until) = ["article", "main", "body"]
        .iter()
        .find_map(|name| content_of(&text, &tags, name))
        .unwrap_or((0, text.len()));
    let body = strip(&text, &tags, from, until);

    let inner = self::tags(&body);
    let breaks: Vec<usize> = inner
        .iter()
        .enumerate()
        .filter(|(_, tag)| !tag.closing && tag.name.eq_ignore_ascii_case("h1"))
        .map(|(index, _)| index)
        .collect();

    let mut chapters = Vec::new();
    let mut toc = Vec::new();

    if breaks.len() < 2 {
        let title = breaks
            .first()
            .map(|index| heading_text(&body, &inner, *index))
            .filter(|title| !title.is_empty());
        if meta.title.trim().is_empty() {
            if let Some(heading) = &title {
                meta.title = heading.clone();
            }
        }
        chapters.push(chapter(0, title, &body));
    } else {
        let opening = &body[..inner[breaks[0]].start];
        if !sanitize::text_of(opening).trim().is_empty() {
            chapters.push(chapter(0, None, opening));
        }
        for (position, index) in breaks.iter().enumerate() {
            let start = inner[*index].start;
            let end = breaks
                .get(position + 1)
                .map_or(body.len(), |next| inner[*next].start);
            let title = heading_text(&body, &inner, *index);
            toc.push(TocEntry {
                title: title.clone(),
                chapter: chapters.len(),
                anchor: None,
                children: Vec::new(),
            });
            let title = (!title.is_empty()).then_some(title);
            chapters.push(chapter(chapters.len(), title, &body[start..end]));
        }
    }

    if chapters
        .iter()
        .all(|c| sanitize::text_of(&c.html).is_empty())
    {
        return Err(Error::malformed(FORMAT, "it holds no readable text"));
    }
    if meta.title.trim().is_empty() {
        meta.title = super::title_from_filename(source_name);
    }

    Ok(ParsedBook {
        meta,
        format: Format::Html,
        chapters,
        toc,
        cover: None,
        resources: Vec::new(),
    })
}

fn chapter(index: usize, title: Option<String>, html: &str) -> Chapter {
    Chapter {
        id: (index + 1).to_string(),
        title,
        // A saved page names its images and links by URL, and we hold neither
        // the files nor the network.
        html: sanitize::clean_fragment(&sanitize::rewrite_refs(html, &|_| None)),
    }
}

/// Honour a declared charset before guessing at one. Only the head is read:
/// the declaration is required to be in the first kilobyte, and a byte scan
/// avoids having to decode twice.
fn decode(bytes: &[u8]) -> String {
    let head = &bytes[..bytes.len().min(4096)];
    let head = String::from_utf8_lossy(head).to_lowercase();
    let declared = declared_charset(&head)
        .and_then(|label| encoding_rs::Encoding::for_label(label.trim().as_bytes()));
    match declared {
        Some(encoding) => encoding.decode(bytes).0.into_owned(),
        None => super::txt::decode(bytes),
    }
}

fn declared_charset(head: &str) -> Option<String> {
    for tag in tags(head) {
        if tag.closing || !tag.name.eq_ignore_ascii_case("meta") {
            continue;
        }
        if let Some(charset) = attr(tag.attrs, "charset") {
            return Some(charset);
        }
        let is_content_type = attr(tag.attrs, "http-equiv")
            .is_some_and(|value| value.trim().eq_ignore_ascii_case("content-type"));
        if is_content_type {
            if let Some(content) = attr(tag.attrs, "content") {
                if let Some((_, label)) = content.split_once("charset=") {
                    return Some(label.split(';').next().unwrap_or(label).to_string());
                }
            }
        }
    }
    None
}

fn read_meta(html: &str, tags: &[Tag]) -> BookMeta {
    let mut meta = BookMeta::default();
    if let Some((from, until)) = content_of(html, tags, "title") {
        meta.title = sanitize::text_of(&html[from..until]);
    }
    for tag in tags {
        if tag.closing {
            continue;
        }
        if tag.name.eq_ignore_ascii_case("html") && meta.language.is_none() {
            meta.language = attr(tag.attrs, "lang").filter(|l| !l.trim().is_empty());
        }
        if !tag.name.eq_ignore_ascii_case("meta") {
            continue;
        }
        let Some(name) = attr(tag.attrs, "name") else {
            continue;
        };
        let Some(content) = attr(tag.attrs, "content").map(|c| sanitize::text_of(&c)) else {
            continue;
        };
        if content.is_empty() {
            continue;
        }
        match name.trim().to_lowercase().as_str() {
            "author" => meta.authors.push(content),
            "description" if meta.description.is_none() => meta.description = Some(content),
            _ => {}
        }
    }
    meta
}

fn heading_text(html: &str, tags: &[Tag], open: usize) -> String {
    match closing_index(tags, open) {
        Some(close) => sanitize::text_of(&html[tags[open].end..tags[close].start]),
        None => String::new(),
    }
}

struct Tag<'a> {
    /// Byte offset of the `<`.
    start: usize,
    /// Byte offset just past the `>`.
    end: usize,
    name: &'a str,
    attrs: &'a str,
    closing: bool,
    self_closing: bool,
}

/// A tag scanner, not a parser: a saved page is rarely well formed, and every
/// use here is a search for one element rather than a walk of a tree.
fn tags(html: &str) -> Vec<Tag<'_>> {
    let bytes = html.as_bytes();
    let mut out = Vec::new();
    let mut index = 0;

    while index < bytes.len() {
        if bytes[index] != b'<' {
            index += 1;
            continue;
        }
        let rest = &html[index..];
        if let Some(after) = rest.strip_prefix("<!--") {
            index += after.find("-->").map_or(rest.len(), |end| end + 7);
            continue;
        }
        if rest.starts_with("<!") || rest.starts_with("<?") {
            index += rest.find('>').map_or(rest.len(), |end| end + 1);
            continue;
        }
        let closing = rest.starts_with("</");
        let name_at = if closing { 2 } else { 1 };
        if !rest
            .as_bytes()
            .get(name_at)
            .is_some_and(u8::is_ascii_alphabetic)
        {
            index += 1;
            continue;
        }

        let gt = tag_end(rest);
        let end = (gt + 1).min(rest.len());
        let body = &rest[name_at..gt];
        let name_len = body
            .find(|c: char| c.is_ascii_whitespace() || c == '/')
            .unwrap_or(body.len());
        let name = &body[..name_len];
        let attrs = &body[name_len..];
        let self_closing = attrs.trim_end().ends_with('/')
            || VOID.iter().any(|void| name.eq_ignore_ascii_case(void));
        out.push(Tag {
            start: index,
            end: index + end,
            name,
            attrs,
            closing,
            self_closing,
        });
        index += end;

        if !closing && !self_closing && RAW_TEXT.iter().any(|raw| name.eq_ignore_ascii_case(raw)) {
            if let Some(at) = find_close(&html[index..], name) {
                index += at;
            }
        }
    }
    out
}

/// Offset of the next `</name`, whatever its case.
fn find_close(html: &str, name: &str) -> Option<usize> {
    let bytes = html.as_bytes();
    let name = name.as_bytes();
    let last = bytes.len().checked_sub(name.len() + 2)?;
    (0..=last).find(|index| {
        bytes[*index] == b'<'
            && bytes[index + 1] == b'/'
            && bytes[index + 2..index + 2 + name.len()].eq_ignore_ascii_case(name)
    })
}

/// Index of the `>` that closes a tag, or the length of the input if there is
/// none. Quoted attribute values may contain `>`.
fn tag_end(rest: &str) -> usize {
    let bytes = rest.as_bytes();
    let mut quote = 0u8;
    for (index, &byte) in bytes.iter().enumerate().skip(1) {
        if quote != 0 {
            if byte == quote {
                quote = 0;
            }
        } else if byte == b'"' || byte == b'\'' {
            quote = byte;
        } else if byte == b'>' {
            return index;
        }
    }
    bytes.len()
}

fn attr(attrs: &str, wanted: &str) -> Option<String> {
    let bytes = attrs.as_bytes();
    let mut index = 0;
    while index < bytes.len() {
        while index < bytes.len() && (bytes[index].is_ascii_whitespace() || bytes[index] == b'/') {
            index += 1;
        }
        let start = index;
        while index < bytes.len()
            && !bytes[index].is_ascii_whitespace()
            && bytes[index] != b'='
            && bytes[index] != b'/'
        {
            index += 1;
        }
        if index == start {
            index += 1;
            continue;
        }
        let name = &attrs[start..index];
        while index < bytes.len() && bytes[index].is_ascii_whitespace() {
            index += 1;
        }
        let mut value = "";
        if index < bytes.len() && bytes[index] == b'=' {
            index += 1;
            while index < bytes.len() && bytes[index].is_ascii_whitespace() {
                index += 1;
            }
            let quote = bytes
                .get(index)
                .copied()
                .filter(|q| *q == b'"' || *q == b'\'');
            if let Some(quote) = quote {
                index += 1;
                let start = index;
                while index < bytes.len() && bytes[index] != quote {
                    index += 1;
                }
                value = &attrs[start..index];
                index += 1;
            } else {
                let start = index;
                while index < bytes.len() && !bytes[index].is_ascii_whitespace() {
                    index += 1;
                }
                value = &attrs[start..index];
            }
        }
        if name.eq_ignore_ascii_case(wanted) {
            return Some(value.to_string());
        }
    }
    None
}

/// Byte range between the first `<name>` and its match.
fn content_of(html: &str, tags: &[Tag], name: &str) -> Option<(usize, usize)> {
    let open = tags
        .iter()
        .position(|tag| !tag.closing && tag.name.eq_ignore_ascii_case(name))?;
    if tags[open].self_closing {
        return None;
    }
    let close = closing_index(tags, open);
    Some((tags[open].end, close.map_or(html.len(), |c| tags[c].start)))
}

fn closing_index(tags: &[Tag], open: usize) -> Option<usize> {
    if tags[open].self_closing {
        return None;
    }
    let name = tags[open].name;
    let mut depth = 0usize;
    for (index, tag) in tags.iter().enumerate().skip(open) {
        if !tag.name.eq_ignore_ascii_case(name) {
            continue;
        }
        if tag.closing {
            depth -= 1;
            if depth == 0 {
                return Some(index);
            }
        } else if !tag.self_closing {
            depth += 1;
        }
    }
    None
}

/// The region with its page furniture cut out, tags and all.
fn strip(html: &str, tags: &[Tag], from: usize, until: usize) -> String {
    let mut out = String::with_capacity(until.saturating_sub(from));
    let mut cursor = from;
    let mut index = 0;

    while index < tags.len() {
        let tag = &tags[index];
        if tag.start < cursor {
            index += 1;
            continue;
        }
        if tag.start >= until {
            break;
        }
        let furniture = !tag.closing
            && FURNITURE
                .iter()
                .any(|name| tag.name.eq_ignore_ascii_case(name));
        if !furniture {
            index += 1;
            continue;
        }
        out.push_str(&html[cursor..tag.start]);
        let past = if tag.self_closing {
            tag.end
        } else {
            closing_index(tags, index).map_or(until, |close| tags[close].end)
        };
        // `until` is past this tag's start, so the cursor always moves forward
        // and the walk below always consumes at least this tag.
        cursor = past.max(tag.end).min(until);
        while index < tags.len() && tags[index].start < cursor {
            index += 1;
        }
    }
    out.push_str(html.get(cursor..until).unwrap_or_default());
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn book(source: &str) -> ParsedBook {
        parse(source.as_bytes(), "page.html").expect("parses")
    }

    #[test]
    fn the_title_element_and_author_meta_name_the_book() {
        let book = book(
            r#"<html lang="fr"><head><title>Le Corbeau &amp; le Renard</title>
               <meta name="author" content="Jean de La Fontaine">
               <meta name="description" content="A fable."></head>
               <body><p>Maître Corbeau, sur un arbre perché.</p></body></html>"#,
        );
        assert_eq!(book.meta.title, "Le Corbeau & le Renard");
        assert_eq!(book.meta.authors, vec!["Jean de La Fontaine"]);
        assert_eq!(book.meta.description.as_deref(), Some("A fable."));
        assert_eq!(book.meta.language.as_deref(), Some("fr"));
    }

    #[test]
    fn an_article_is_preferred_to_the_whole_body() {
        let book = book(
            "<body><nav><a href=\"/x\">Home</a></nav><article><p>The prose.</p></article>\
             <p>A stray paragraph outside.</p></body>",
        );
        let html = &book.chapters[0].html;
        assert!(html.contains("The prose."), "{html}");
        assert!(!html.contains("stray"), "{html}");
        assert!(!html.contains("Home"), "{html}");
    }

    #[test]
    fn main_is_used_when_there_is_no_article() {
        let book = book("<body><nav>Menu</nav><main><p>The prose.</p></main></body>");
        assert!(book.chapters[0].html.contains("The prose."));
        assert!(!book.chapters[0].html.contains("Menu"));
    }

    #[test]
    fn page_furniture_is_removed_with_its_contents() {
        let book = book(
            "<body><header><h2>Site</h2></header><nav><ul><li>One</li></ul></nav>\
             <p>Kept.</p><aside><p>Related reading</p></aside>\
             <script>var a = 1 < 2;</script><style>p{color:red}</style>\
             <footer><p>Copyright</p></footer></body>",
        );
        let html = &book.chapters[0].html;
        assert!(html.contains("Kept."), "{html}");
        for gone in ["Site", "One", "Related", "Copyright", "color", "var a"] {
            assert!(!html.contains(gone), "{gone} survived in {html}");
        }
    }

    #[test]
    fn nested_furniture_does_not_cut_the_prose_short() {
        let book = book(
            "<body><p>One.</p><aside><aside><p>Inner</p></aside><p>Outer</p></aside><p>Two.</p></body>",
        );
        let html = &book.chapters[0].html;
        assert!(html.contains("One."), "{html}");
        assert!(html.contains("Two."), "{html}");
        assert!(!html.contains("Inner"), "{html}");
        assert!(!html.contains("Outer"), "{html}");
    }

    #[test]
    fn one_level_one_heading_is_the_title_and_not_a_division() {
        let book = parse(
            b"<body><h1>The Only Heading</h1><p>Prose beneath it.</p></body>",
            "page.html",
        )
        .expect("parses");
        assert_eq!(book.chapters.len(), 1);
        assert_eq!(book.meta.title, "The Only Heading");
        assert!(book.chapters[0].html.contains("<h1>The Only Heading</h1>"));
    }

    #[test]
    fn several_level_one_headings_divide_the_page() {
        let book = book(
            "<html><head><title>Collected</title></head><body><p>A preamble.</p>\
             <h1>One</h1><p>First.</p><h1>Two</h1><p>Second.</p></body></html>",
        );
        assert_eq!(book.chapters.len(), 3);
        assert_eq!(book.chapters[0].title, None);
        assert!(book.chapters[0].html.contains("A preamble."));
        assert_eq!(book.chapters[1].title.as_deref(), Some("One"));
        assert!(book.chapters[2].html.contains("Second."));
        assert!(!book.chapters[1].html.contains("Second."));
        assert_eq!(book.toc.len(), 2);
        assert_eq!(book.toc[0].chapter, 1);
        assert_eq!(book.meta.title, "Collected");
    }

    #[test]
    fn remote_references_are_never_emitted() {
        let book = book(
            r##"<body><p><img src="https://example.invalid/plate.png" alt="plate">
               <a href="https://example.invalid/">a link</a>
               <a href="#note">a note</a></p></body>"##,
        );
        let html = &book.chapters[0].html;
        assert!(!html.contains("http"), "{html}");
        assert!(!html.contains("<img"), "{html}");
        assert!(html.contains("a link"), "{html}");
        assert!(html.contains(r##"href="#note""##), "{html}");
    }

    #[test]
    fn event_handlers_and_publisher_styling_do_not_survive() {
        let book =
            book(r#"<body><p class="lede" style="color:red" onclick="steal()">Text.</p></body>"#);
        assert_eq!(book.chapters[0].html, "<p>Text.</p>");
    }

    #[test]
    fn a_declared_charset_is_honoured() {
        let source = "<html><head><meta charset=\"windows-1251\"><title>Книга</title></head>\
                      <body><p>Он шёл по улице.</p></body></html>";
        let (bytes, _, had_errors) = encoding_rs::WINDOWS_1251.encode(source);
        assert!(!had_errors);
        let book = parse(&bytes, "page.html").expect("parses");
        assert_eq!(book.meta.title, "Книга");
        assert!(book.chapters[0].html.contains("Он шёл по улице."));
    }

    #[test]
    fn a_page_with_no_prose_is_an_error() {
        assert!(parse(
            b"<html><head><title>Nothing</title></head><body></body></html>",
            "x.html"
        )
        .is_err());
        assert!(parse(b"", "x.html").is_err());
    }

    #[test]
    fn a_page_with_no_title_falls_back_to_the_filename() {
        let book = parse(
            b"<p>Some prose with no title at all.</p>",
            "the_saved_page.html",
        )
        .expect("parses");
        assert_eq!(book.meta.title, "the saved page");
    }

    #[test]
    fn odd_input_does_not_panic() {
        for source in [
            "<p",
            "<",
            "<<<",
            "<p>unclosed",
            "</p>",
            "<a href=\"unterminated>text",
            "<!-- unterminated",
            "<article>",
            "<article><article>x",
            "<nav>",
            "<nav><p>x",
            "<title>",
            "<script>a<b",
            "<h1>one<h1>two",
            "\u{1F600}<p>a</p>",
            "<body>é</body>",
        ] {
            let _ = parse(source.as_bytes(), "x.html");
        }
        let _ = parse(&[0xFF, 0xFE, 0x00, 0x41], "x.html");
    }
}
