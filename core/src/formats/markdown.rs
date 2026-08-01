//! Markdown parsing.
//!
//! CommonMark via pulldown-cmark. Split into chapters on level-1 and
//! level-2 headings.
//!
//! See the contract in [`super`] — it is binding, not advisory.

use pulldown_cmark::{CowStr, Event, HeadingLevel, Options, Parser, Tag, TagEnd};

use crate::model::{BookMeta, Chapter, Format, ParsedBook, TocEntry};
use crate::sanitize;
use crate::{Error, Result};

const FORMAT: &str = "Markdown";

/// Parse a Markdown file into the normalised model.
///
/// `source_name` is the original filename or the last path segment of the URL;
/// use it only as a fallback title.
pub fn parse(bytes: &[u8], source_name: &str) -> Result<ParsedBook> {
    let text = super::txt::decode(bytes);
    let mut events: Vec<Event> = Parser::new_ext(&text, options()).collect();
    if events.is_empty() {
        return Err(Error::malformed(FORMAT, "it contains no text"));
    }

    let mut meta = take_metadata(&mut events);
    let headings = headings(&mut events);

    let split = split_level(&headings);
    if meta.title.trim().is_empty() {
        meta.title = headings
            .iter()
            .find(|h| !h.nested)
            .map(|h| h.title.clone())
            .unwrap_or_else(|| super::title_from_filename(source_name));
    }

    let mut chapters = Vec::new();
    let mut toc = Vec::new();

    let opening = split
        .and_then(|level| headings.iter().find(|h| h.divides(level)))
        .map_or(events.len(), |h| h.start);
    let front = render(&events[..opening]);
    // With one level-1 heading and level-2 chapters, that heading is the
    // book's title page and holds nothing else.
    if !front.is_empty() && sanitize::text_of(&front).trim() != meta.title.trim() {
        chapters.push(Chapter {
            id: "1".to_string(),
            title: None,
            html: front,
        });
    }

    if let Some(level) = split {
        let starts: Vec<&Heading> = headings.iter().filter(|h| h.divides(level)).collect();
        for (index, heading) in starts.iter().enumerate() {
            let until = starts
                .get(index + 1)
                .map_or(events.len(), |next| next.start);
            let chapter = chapters.len();
            toc.push(TocEntry {
                title: heading.title.clone(),
                chapter,
                anchor: None,
                children: sub_entries(&headings, heading.start, until, level, chapter),
            });
            chapters.push(Chapter {
                id: (chapter + 1).to_string(),
                title: Some(heading.title.clone()),
                html: render(&events[heading.start..until]),
            });
        }
    } else if chapters.is_empty() {
        chapters.push(Chapter {
            id: "1".to_string(),
            title: headings.first().map(|h| h.title.clone()),
            html: render(&events),
        });
        let shallowest = headings.iter().map(|h| h.level).min();
        toc = headings
            .iter()
            .filter(|h| Some(h.level) == shallowest)
            .map(|h| TocEntry {
                title: h.title.clone(),
                chapter: 0,
                anchor: Some(h.anchor.clone()),
                children: Vec::new(),
            })
            .collect();
    }

    Ok(ParsedBook {
        meta,
        format: Format::Markdown,
        chapters,
        toc,
        cover: None,
        resources: Vec::new(),
    })
}

fn options() -> Options {
    Options::ENABLE_TABLES
        | Options::ENABLE_FOOTNOTES
        | Options::ENABLE_STRIKETHROUGH
        | Options::ENABLE_TASKLISTS
        | Options::ENABLE_SMART_PUNCTUATION
        | Options::ENABLE_HEADING_ATTRIBUTES
        | Options::ENABLE_YAML_STYLE_METADATA_BLOCKS
}

struct Heading {
    level: HeadingLevel,
    title: String,
    anchor: String,
    /// Index of the `Start` event, so a chapter can begin at its own heading.
    start: usize,
    /// Inside a blockquote or a list item. Cutting the event stream there
    /// would leave both halves unbalanced, so such a heading divides nothing.
    nested: bool,
}

impl Heading {
    fn divides(&self, level: HeadingLevel) -> bool {
        self.level == level && !self.nested
    }
}

/// Read the headings, giving each one an anchor. A file that carries its own
/// heading identifiers keeps them; the rest are named after their text, which
/// is what every other Markdown renderer does and so what any link written
/// against the file will expect.
fn headings(events: &mut [Event]) -> Vec<Heading> {
    let mut out: Vec<Heading> = Vec::new();
    let mut open: Option<(usize, HeadingLevel, String, bool)> = None;
    let mut depth = 0usize;

    for index in 0..events.len() {
        match &events[index] {
            Event::Start(Tag::Heading { level, .. }) => {
                open = Some((index, *level, String::new(), depth > 0));
                depth += 1;
            }
            Event::End(TagEnd::Heading(_)) => {
                depth = depth.saturating_sub(1);
                let Some((start, level, title, nested)) = open.take() else {
                    continue;
                };
                let title = title.trim().to_string();
                let mut anchor = unique(&slug(&title), &out);
                if let Event::Start(Tag::Heading { id, .. }) = &mut events[start] {
                    match id {
                        Some(existing) => anchor = existing.to_string(),
                        None => *id = Some(CowStr::from(anchor.clone())),
                    }
                }
                out.push(Heading {
                    level,
                    title,
                    anchor,
                    start,
                    nested,
                });
            }
            Event::Text(text) | Event::Code(text) => {
                if let Some((_, _, title, _)) = &mut open {
                    title.push_str(text);
                }
            }
            Event::Start(_) => depth += 1,
            Event::End(_) => depth = depth.saturating_sub(1),
            _ => {}
        }
    }
    out
}

fn slug(title: &str) -> String {
    let mut out = String::with_capacity(title.len());
    for ch in title.chars() {
        if ch.is_alphanumeric() {
            out.extend(ch.to_lowercase());
        } else if !out.ends_with('-') {
            out.push('-');
        }
    }
    let trimmed = out.trim_matches('-');
    if trimmed.is_empty() {
        "heading".to_string()
    } else {
        trimmed.to_string()
    }
}

fn unique(base: &str, taken: &[Heading]) -> String {
    let mut candidate = base.to_string();
    let mut suffix = 1;
    while taken.iter().any(|h| h.anchor == candidate) {
        suffix += 1;
        candidate = format!("{base}-{suffix}");
    }
    candidate
}

/// Level-1 headings divide the book, unless there is only one — in which case
/// it names the book and level 2 divides it.
fn split_level(headings: &[Heading]) -> Option<HeadingLevel> {
    let count = |level: HeadingLevel| headings.iter().filter(|h| h.divides(level)).count();
    let ones = count(HeadingLevel::H1);
    let twos = count(HeadingLevel::H2);
    if ones > 1 {
        Some(HeadingLevel::H1)
    } else if twos > 1 || (ones == 1 && twos == 1) {
        Some(HeadingLevel::H2)
    } else {
        None
    }
}

fn sub_entries(
    headings: &[Heading],
    from: usize,
    until: usize,
    level: HeadingLevel,
    chapter: usize,
) -> Vec<TocEntry> {
    headings
        .iter()
        .filter(|h| h.start > from && h.start < until && !h.nested)
        .filter(|h| h.level as usize == level as usize + 1)
        .map(|h| TocEntry {
            title: h.title.clone(),
            chapter,
            anchor: Some(h.anchor.clone()),
            children: Vec::new(),
        })
        .collect()
}

fn render(events: &[Event]) -> String {
    let mut html = String::new();
    pulldown_cmark::html::push_html(&mut html, events.iter().cloned());
    // A Markdown file names images and links by path or URL; we hold neither
    // the files nor the network, so images go and links become their own text.
    sanitize::clean_fragment(&sanitize::rewrite_refs(&html, &|_| None))
}

/// Read and remove a YAML front-matter block.
///
/// Only the flat `key: value` shape is understood, plus a `- item` list under
/// a key. Anything richer is dropped rather than guessed at.
fn take_metadata(events: &mut Vec<Event>) -> BookMeta {
    let Some(start) = events
        .iter()
        .position(|e| matches!(e, Event::Start(Tag::MetadataBlock(_))))
    else {
        return BookMeta::default();
    };
    let Some(end) = events[start..]
        .iter()
        .position(|e| matches!(e, Event::End(TagEnd::MetadataBlock(_))))
        .map(|offset| start + offset)
    else {
        return BookMeta::default();
    };

    let block: String = events[start..=end]
        .iter()
        .filter_map(|e| match e {
            Event::Text(text) => Some(text.to_string()),
            _ => None,
        })
        .collect();
    events.drain(start..=end);

    let mut meta = BookMeta::default();
    let mut field = String::new();
    for line in block.lines() {
        if let Some(item) = line.trim().strip_prefix("- ") {
            assign(&mut meta, &field, unquote(item));
            continue;
        }
        let Some((key, value)) = line.split_once(':') else {
            continue;
        };
        if key.starts_with([' ', '\t']) {
            continue;
        }
        field = key.trim().to_lowercase();
        let value = value.trim();
        if let Some(list) = value.strip_prefix('[').and_then(|v| v.strip_suffix(']')) {
            for item in list.split(',') {
                assign(&mut meta, &field, unquote(item));
            }
        } else {
            assign(&mut meta, &field, unquote(value));
        }
    }
    meta
}

fn assign(meta: &mut BookMeta, field: &str, value: &str) {
    if value.is_empty() {
        return;
    }
    match field {
        "title" if meta.title.is_empty() => meta.title = value.to_string(),
        "author" | "authors" => meta.authors.push(value.to_string()),
        "language" | "lang" if meta.language.is_none() => meta.language = Some(value.to_string()),
        "publisher" if meta.publisher.is_none() => meta.publisher = Some(value.to_string()),
        "description" if meta.description.is_none() => meta.description = Some(value.to_string()),
        "date" | "published" if meta.published.is_none() => {
            meta.published = Some(value.to_string())
        }
        _ => {}
    }
}

fn unquote(value: &str) -> &str {
    let value = value.trim();
    for quote in ['"', '\''] {
        if let Some(inner) = value
            .strip_prefix(quote)
            .and_then(|v| v.strip_suffix(quote))
        {
            return inner;
        }
    }
    value
}

#[cfg(test)]
mod tests {
    use super::*;

    fn book(source: &str) -> ParsedBook {
        parse(source.as_bytes(), "notes.md").expect("parses")
    }

    #[test]
    fn level_one_headings_divide_the_book() {
        let book = book("# One\n\nFirst.\n\n# Two\n\nSecond.\n\n# Three\n\nThird.\n");
        assert_eq!(book.chapters.len(), 3);
        assert_eq!(book.chapters[1].title.as_deref(), Some("Two"));
        assert!(book.chapters[1].html.contains("<p>Second.</p>"));
        assert!(!book.chapters[1].html.contains("Third"));
        assert_eq!(book.meta.title, "One");
    }

    #[test]
    fn a_lone_level_one_heading_is_the_title_and_level_two_divides() {
        let book = book("# The Book\n\n## One\n\nFirst.\n\n## Two\n\nSecond.\n");
        assert_eq!(book.meta.title, "The Book");
        assert_eq!(book.chapters.len(), 2);
        assert_eq!(book.chapters[0].title.as_deref(), Some("One"));
        assert_eq!(book.chapters[1].title.as_deref(), Some("Two"));
        assert!(!book.chapters[0].html.contains("The Book"));
    }

    #[test]
    fn matter_before_the_first_chapter_is_kept() {
        let book = book(
            "# The Book\n\nA note before anything else.\n\n## One\n\nFirst.\n\n## Two\n\nSecond.\n",
        );
        assert_eq!(book.chapters.len(), 3);
        assert_eq!(book.chapters[0].title, None);
        assert!(book.chapters[0]
            .html
            .contains("A note before anything else."));
        assert_eq!(book.toc.len(), 2);
        assert_eq!(book.toc[0].chapter, 1);
    }

    #[test]
    fn a_file_with_no_headings_is_one_chapter() {
        let book = book("Just prose.\n\nAnd more of it.\n");
        assert_eq!(book.chapters.len(), 1);
        assert_eq!(book.chapters[0].title, None);
        assert_eq!(book.meta.title, "notes");
        assert!(book.toc.is_empty());
    }

    #[test]
    fn sub_headings_become_toc_children_with_anchors() {
        let book = book("# One\n\n## A Part\n\nx\n\n# Two\n\n## Another Part\n\ny\n");
        assert_eq!(book.toc.len(), 2);
        assert_eq!(book.toc[0].children.len(), 1);
        assert_eq!(book.toc[0].children[0].title, "A Part");
        assert_eq!(book.toc[0].children[0].anchor.as_deref(), Some("a-part"));
        assert_eq!(book.toc[0].children[0].chapter, 0);
        assert!(book.chapters[0].html.contains(r#"id="a-part""#));
    }

    #[test]
    fn repeated_headings_get_distinct_anchors() {
        let book = book("# One\n\n## Notes\n\nx\n\n# Two\n\n## Notes\n\ny\n");
        assert_eq!(book.toc[0].children[0].anchor.as_deref(), Some("notes"));
        assert_eq!(book.toc[1].children[0].anchor.as_deref(), Some("notes-2"));
    }

    #[test]
    fn front_matter_supplies_metadata_and_does_not_appear_in_the_text() {
        let book = book(
            "---\ntitle: The Shape of Things\nauthors: [A. Nother, B. Third]\nlanguage: fr\n---\n\n# One\n\nFirst.\n\n# Two\n\nSecond.\n",
        );
        assert_eq!(book.meta.title, "The Shape of Things");
        assert_eq!(book.meta.authors, vec!["A. Nother", "B. Third"]);
        assert_eq!(book.meta.language.as_deref(), Some("fr"));
        assert!(!book.chapters[0].html.contains("title:"));
    }

    #[test]
    fn a_yaml_list_of_authors_is_read() {
        let book = book("---\ntitle: X\nauthors:\n  - One Writer\n  - Two Writer\n---\n\ntext\n");
        assert_eq!(book.meta.authors, vec!["One Writer", "Two Writer"]);
    }

    #[test]
    fn inline_html_and_scripts_do_not_survive() {
        let book = book("Text.\n\n<script>alert(1)</script>\n\n<p onclick=\"x()\">Tagged.</p>\n");
        let html = &book.chapters[0].html;
        assert!(!html.contains("script"), "{html}");
        assert!(!html.contains("onclick"), "{html}");
        assert!(html.contains("Tagged."), "{html}");
    }

    #[test]
    fn remote_references_are_never_emitted() {
        let book = book(
            "![plate](https://example.invalid/plate.png)\n\nSee [the site](https://example.invalid/) for more.\n\n![local](images/plate.png)\n",
        );
        let html = &book.chapters[0].html;
        assert!(!html.contains("http"), "{html}");
        assert!(!html.contains("images/plate.png"), "{html}");
        assert!(!html.contains("<img"), "{html}");
        assert!(html.contains("See the site for more."), "{html}");
    }

    #[test]
    fn structure_a_book_uses_survives() {
        let book = book(
            "Text with *emphasis*, **strength**, and `code`.\n\n> A quotation.\n\n- one\n- two\n\n| a | b |\n| - | - |\n| 1 | 2 |\n\n```rust\nfn main() {}\n```\n",
        );
        let html = &book.chapters[0].html;
        for tag in [
            "<em>",
            "<strong>",
            "<code>",
            "<blockquote>",
            "<li>",
            "<td>",
            "<pre>",
        ] {
            assert!(html.contains(tag), "{tag} was dropped from {html}");
        }
    }

    #[test]
    fn footnotes_stay_inside_the_chapter() {
        let book = book("A claim.[^1]\n\n[^1]: The evidence.\n");
        let html = &book.chapters[0].html;
        assert!(html.contains("The evidence."), "{html}");
        assert!(html.contains("href=\"#1\""), "{html}");
    }

    #[test]
    fn a_heading_inside_a_quotation_divides_nothing() {
        let book = book("# One\n\n> ## Quoted\n>\n> Text.\n\n# Two\n\nMore.\n");
        assert_eq!(book.chapters.len(), 2);
        assert!(book.chapters[0].html.contains("<blockquote>"));
        assert!(book.chapters[0].html.contains("Quoted"));
        assert!(book.toc[0].children.is_empty());
    }

    #[test]
    fn an_empty_file_is_an_error() {
        assert!(parse(b"", "notes.md").is_err());
    }

    #[test]
    fn odd_input_does_not_panic() {
        for source in [
            "---\n",
            "---\n---\n",
            "#\n",
            "######\n",
            "# \n\n# \n",
            "[a](<>)\n",
            "<!-- unterminated\n",
            "```\nunterminated\n",
            "| broken |\n| --\n",
            "\u{0}\u{1}\u{FFFD}\n",
        ] {
            let _ = parse(source.as_bytes(), "notes.md");
        }
        let _ = parse(&[0xFF, 0xFE, 0x00], "notes.md");
    }
}
