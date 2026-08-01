//! Plain text parsing.
//!
//! Detect the encoding, then infer structure: chapter headings, blank-line
//! paragraph breaks, and the Project Gutenberg header and licence blocks,
//! which should be trimmed.
//!
//! See the contract in [`super`] — it is binding, not advisory.

use std::borrow::Cow;

use crate::model::{BookMeta, Chapter, Format, ParsedBook, TocEntry};
use crate::sanitize;
use crate::{Error, Result};

const FORMAT: &str = "Plain text";

/// Longest line still read as display matter — a title, a line of verse —
/// rather than as one line of a wrapped paragraph. Text files are wrapped
/// somewhere between 60 and 75 columns, so nothing this short is a full line
/// of prose.
const DISPLAY_WIDTH: usize = 50;

/// Longest line that can be a heading.
const HEADING_WIDTH: usize = 70;

/// Most lines a heading may occupy: the label, and a title set beneath it.
const HEADING_LINES: usize = 3;

/// Largest leading block that may be discarded as a title page.
const FRONT_MATTER_CHARS: usize = 1200;

/// Longest run of characters an underscore pair may emphasise.
const EMPHASIS_SPAN: usize = 120;

/// Parse a Plain text file into the normalised model.
///
/// `source_name` is the original filename or the last path segment of the URL;
/// use it only as a fallback title.
pub fn parse(bytes: &[u8], source_name: &str) -> Result<ParsedBook> {
    let decoded = decode(bytes);
    let text = normalise(&decoded);
    let (body, mut meta) = strip_gutenberg(&text);

    let blocks = blocks(body);
    if blocks.is_empty() {
        return Err(Error::malformed(FORMAT, "it contains no text"));
    }

    let headings = headings(&blocks);
    let opening = headings.first().map_or(blocks.len(), |h| h.block);
    let front = &blocks[..opening];
    let dropped = !headings.is_empty() && is_front_matter(front);
    if dropped {
        adopt_front_matter(front, &mut meta);
    }

    let mut chapters = Vec::new();
    let mut toc = Vec::new();

    if !dropped && !front.is_empty() {
        chapters.push(chapter(chapters.len(), None, front));
    }
    for (index, heading) in headings.iter().enumerate() {
        let until = headings
            .get(index + 1)
            .map_or(blocks.len(), |next| next.block);
        let body = &blocks[heading.block + 1..until];
        toc.push(TocEntry {
            title: heading.title.clone(),
            chapter: chapters.len(),
            anchor: None,
            children: Vec::new(),
        });
        chapters.push(chapter(chapters.len(), Some(heading), body));
    }

    if meta.title.trim().is_empty() {
        meta.title = super::title_from_filename(source_name);
    }

    Ok(ParsedBook {
        meta,
        format: Format::Txt,
        chapters,
        toc,
        cover: None,
        resources: Vec::new(),
    })
}

/// Decode bytes that are meant to be text and carry no declared encoding.
///
/// Shared with the HTML and Markdown parsers, which arrive here once they have
/// failed to find a declaration of their own.
pub(crate) fn decode(bytes: &[u8]) -> String {
    // chardetng deliberately does not consider UTF-16, and a file that is
    // valid UTF-8 needs no guess at all: the detector is wanted only for the
    // legacy single-byte encodings, and left to itself it will call a short
    // ASCII file windows-1252.
    let encoding = if bytes.starts_with(&[0xFF, 0xFE]) {
        encoding_rs::UTF_16LE
    } else if bytes.starts_with(&[0xFE, 0xFF]) {
        encoding_rs::UTF_16BE
    } else if std::str::from_utf8(bytes).is_ok() {
        encoding_rs::UTF_8
    } else {
        let mut detector = chardetng::EncodingDetector::new(chardetng::Iso2022JpDetection::Allow);
        detector.feed(bytes, true);
        detector.guess(None, chardetng::Utf8Detection::Allow)
    };
    encoding.decode(bytes).0.into_owned()
}

/// One line ending, and a form feed read as the blank line it stands for.
fn normalise(text: &str) -> Cow<'_, str> {
    if !text.contains(['\r', '\u{0C}']) {
        return Cow::Borrowed(text);
    }
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    while let Some(ch) = chars.next() {
        match ch {
            '\r' => {
                chars.next_if_eq(&'\n');
                out.push('\n');
            }
            '\u{0C}' => out.push('\n'),
            _ => out.push(ch),
        }
    }
    Cow::Owned(out)
}

/// Blank-line separated runs of lines. Trailing whitespace is gone; leading
/// whitespace survives, because indentation is the only structural mark a text
/// file has.
fn blocks(text: &str) -> Vec<Vec<&str>> {
    let mut out = Vec::new();
    let mut current: Vec<&str> = Vec::new();
    for line in text.lines() {
        let line = line.trim_end();
        if line.is_empty() {
            if !current.is_empty() {
                out.push(std::mem::take(&mut current));
            }
        } else {
            current.push(line);
        }
    }
    if !current.is_empty() {
        out.push(current);
    }
    out
}

struct Heading {
    block: usize,
    tier: u8,
    title: String,
}

/// Headings of the strongest kind the file uses.
///
/// A book sets its chapters one way. Mixing the kinds turns a title page or a
/// shouted line of dialogue into a chapter, so the strongest kind present wins
/// outright and the weaker candidates are read as ordinary text.
fn headings(blocks: &[Vec<&str>]) -> Vec<Heading> {
    let mut found: Vec<Heading> = blocks
        .iter()
        .enumerate()
        .filter_map(|(block, lines)| {
            heading_of(lines).map(|(tier, title)| Heading { block, tier, title })
        })
        .collect();

    let count = |tier: u8| found.iter().filter(|h| h.tier == tier).count();
    let chosen = (1..=3u8)
        .find(|tier| count(*tier) >= 2)
        .or_else(|| (1..=3u8).find(|tier| count(*tier) == 1));
    match chosen {
        Some(tier) => {
            found.retain(|h| h.tier == tier);
            found
        }
        None => Vec::new(),
    }
}

fn heading_of(lines: &[&str]) -> Option<(u8, String)> {
    if lines.len() > HEADING_LINES {
        return None;
    }
    if lines
        .iter()
        .any(|l| l.trim().chars().count() > HEADING_WIDTH)
    {
        return None;
    }
    let first = lines.first()?;
    if indent(first) > 0 {
        return None;
    }
    let first = first.trim();
    let tier = if is_labelled(first) {
        1
    } else if is_numeral(first) {
        2
    } else if lines.len() == 1 && is_shouted(first) {
        3
    } else {
        return None;
    };

    let mut title = first.to_string();
    let rest: Vec<&str> = lines[1..].iter().map(|l| l.trim()).collect();
    if !rest.is_empty() {
        if !title.ends_with(['.', ':', '!', '?', '\u{2014}']) {
            title.push('.');
        }
        title.push(' ');
        title.push_str(&rest.join(" "));
    }
    Some((tier, title))
}

/// What kind of heading a single line looks like, 1 being the strongest, or
/// `None` for ordinary text.
///
/// Shared with the PDF parser: once it has put the lines of a page back into
/// paragraphs it has exactly this question to answer.
pub(crate) fn heading_tier(line: &str) -> Option<u8> {
    let line = line.trim();
    if line.chars().count() > HEADING_WIDTH {
        None
    } else if is_labelled(line) {
        Some(1)
    } else if is_numeral(line) {
        Some(2)
    } else if is_shouted(line) {
        Some(3)
    } else {
        None
    }
}

/// `CHAPTER IV`, `Глава 3`, `Part Two`, `Prologue`.
fn is_labelled(line: &str) -> bool {
    let line = line
        .trim_end_matches(['.', ':', '\u{2014}', '\u{2013}', '-'])
        .trim_end();
    let lower = line.to_lowercase();
    if STANDALONE.contains(&lower.as_str()) {
        return true;
    }
    let mut words = lower.split_whitespace();
    let label = words.next().unwrap_or_default().trim_end_matches('.');
    if !LABELS.contains(&label) {
        return false;
    }
    let mut next = words.next().unwrap_or_default();
    if next == "the" {
        next = words.next().unwrap_or_default();
    }
    is_number_word(next)
}

/// A numeral standing alone on its line.
fn is_numeral(line: &str) -> bool {
    let core = line.trim_end_matches(['.', ')', ':']).trim_end();
    if core.is_empty() {
        return false;
    }
    (core.len() <= 4 && core.chars().all(|c| c.is_ascii_digit())) || is_roman(core)
}

/// An upper-case line, which in a text file is how a heading is shouted when
/// the typesetter had no other means.
fn is_shouted(line: &str) -> bool {
    if line.chars().count() > 60 {
        return false;
    }
    let mut capitals = 0;
    for ch in line.chars().filter(|c| c.is_alphabetic()) {
        if ch.is_lowercase() {
            return false;
        }
        if ch.is_uppercase() {
            capitals += 1;
        }
    }
    capitals >= 2
}

fn is_number_word(word: &str) -> bool {
    let word = word.trim_end_matches(['.', ',', ':', ')', ']']);
    if word.is_empty() {
        return false;
    }
    (word.len() <= 4 && word.chars().all(|c| c.is_ascii_digit()))
        || is_roman(&word.to_uppercase())
        || NUMBER_WORDS.contains(&word)
}

fn is_roman(text: &str) -> bool {
    if text.is_empty() || text.len() > 15 {
        return false;
    }
    // Only canonical numerals count, so that MIX is a number and DIM is a word.
    roman_value(text).is_some_and(|value| value > 0 && roman_digits(value) == text)
}

fn roman_value(text: &str) -> Option<i64> {
    let values: Vec<i64> = text
        .chars()
        .map(|c| match c {
            'I' => Some(1),
            'V' => Some(5),
            'X' => Some(10),
            'L' => Some(50),
            'C' => Some(100),
            'D' => Some(500),
            'M' => Some(1000),
            _ => None,
        })
        .collect::<Option<_>>()?;
    let mut total = 0;
    for (index, value) in values.iter().enumerate() {
        if values.get(index + 1).is_some_and(|next| next > value) {
            total -= value;
        } else {
            total += value;
        }
    }
    Some(total)
}

fn roman_digits(mut value: i64) -> String {
    const TABLE: [(i64, &str); 13] = [
        (1000, "M"),
        (900, "CM"),
        (500, "D"),
        (400, "CD"),
        (100, "C"),
        (90, "XC"),
        (50, "L"),
        (40, "XL"),
        (10, "X"),
        (9, "IX"),
        (5, "V"),
        (4, "IV"),
        (1, "I"),
    ];
    let mut out = String::new();
    for (step, digits) in TABLE {
        while value >= step {
            out.push_str(digits);
            value -= step;
        }
    }
    out
}

#[rustfmt::skip]
const LABELS: [&str; 20] = [
    "chapter", "chap", "book", "part", "section", "canto", "letter", "act", "scene", "kapitel",
    "chapitre", "capitulo", "capítulo", "глава", "часть", "книга", "письмо", "песнь", "действие",
    "явление",
];

#[rustfmt::skip]
const STANDALONE: [&str; 12] = [
    "prologue", "epilogue", "preface", "introduction", "foreword", "afterword", "appendix",
    "пролог", "эпилог", "предисловие", "послесловие", "введение",
];

#[rustfmt::skip]
const NUMBER_WORDS: [&str; 32] = [
    "one", "two", "three", "four", "five", "six", "seven", "eight", "nine", "ten", "eleven",
    "twelve", "thirteen", "fourteen", "fifteen", "sixteen", "seventeen", "eighteen", "nineteen",
    "twenty", "first", "second", "third", "fourth", "fifth", "sixth", "seventh", "eighth", "ninth",
    "tenth", "eleventh", "twelfth",
];

enum Kind {
    /// Verse, a title, a contents listing: lines set as they were written.
    Display,
    /// Uniformly indented prose — an extract, a letter.
    Quote,
    Prose,
}

fn kind(lines: &[&str]) -> Kind {
    if lines
        .iter()
        .all(|l| l.trim().chars().count() <= DISPLAY_WIDTH)
    {
        Kind::Display
    } else if lines.iter().all(|l| indent(l) >= 4) {
        Kind::Quote
    } else {
        Kind::Prose
    }
}

fn indent(line: &str) -> usize {
    line.chars()
        .take_while(|c| *c == ' ' || *c == '\t')
        .map(|c| if c == '\t' { 4 } else { 1 })
        .sum()
}

fn chapter(index: usize, heading: Option<&Heading>, blocks: &[Vec<&str>]) -> Chapter {
    let mut html = String::new();
    if let Some(heading) = heading {
        html.push_str("<h2>");
        html.push_str(&escape(&heading.title));
        html.push_str("</h2>");
    }
    for lines in blocks {
        match kind(lines) {
            Kind::Display => {
                let rendered: Vec<String> =
                    lines.iter().map(|l| emphasise(&escape(l.trim()))).collect();
                html.push_str("<p>");
                html.push_str(&rendered.join("<br>"));
                html.push_str("</p>");
            }
            Kind::Quote => {
                html.push_str("<blockquote>");
                push_paragraphs(&mut html, lines);
                html.push_str("</blockquote>");
            }
            Kind::Prose => push_paragraphs(&mut html, lines),
        }
    }
    Chapter {
        id: (index + 1).to_string(),
        title: heading.map(|h| h.title.clone()),
        html: sanitize::clean_fragment(&html),
    }
}

fn push_paragraphs(html: &mut String, lines: &[&str]) {
    for paragraph in paragraphs(lines) {
        html.push_str("<p>");
        html.push_str(&emphasise(&escape(&paragraph)));
        html.push_str("</p>");
    }
}

/// Join wrapped lines. Some files mark a paragraph by indenting its first line
/// rather than by leaving a blank one, so a line set deeper than the block's
/// own margin starts a new one.
fn paragraphs(lines: &[&str]) -> Vec<String> {
    let base = lines.iter().map(|l| indent(l)).min().unwrap_or(0);
    let mut out: Vec<String> = Vec::new();
    for line in lines {
        match out.last_mut() {
            Some(last) if indent(line) <= base + 1 => {
                last.push(' ');
                last.push_str(line.trim());
            }
            _ => out.push(line.trim().to_string()),
        }
    }
    out
}

fn escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for ch in text.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            _ => out.push(ch),
        }
    }
    out
}

/// `_thus_` is how a text file has marked italics since the first Gutenberg
/// etext. The pair must bracket a short run and sit outside a word, so
/// snake_case in a technical book survives as written.
fn emphasise(text: &str) -> String {
    if !text.contains('_') {
        return text.to_string();
    }
    let chars: Vec<char> = text.chars().collect();
    let mut out = String::with_capacity(text.len());
    let mut index = 0;
    while index < chars.len() {
        let after_word = index > 0 && chars[index - 1].is_alphanumeric();
        if chars[index] == '_' && !after_word {
            if let Some(close) = closing_underscore(&chars, index) {
                out.push_str("<em>");
                out.extend(&chars[index + 1..close]);
                out.push_str("</em>");
                index = close + 1;
                continue;
            }
        }
        out.push(chars[index]);
        index += 1;
    }
    out
}

fn closing_underscore(chars: &[char], open: usize) -> Option<usize> {
    let limit = (open + 2 + EMPHASIS_SPAN).min(chars.len());
    let close = chars.get(open + 1..limit)?.iter().position(|c| *c == '_')? + open + 1;
    let span = &chars[open + 1..close];
    let follows_word = chars.get(close + 1).is_some_and(|c| c.is_alphanumeric());
    let sound = !span.is_empty()
        && !span[0].is_whitespace()
        && !span[span.len() - 1].is_whitespace()
        && span.iter().any(|c| c.is_alphanumeric())
        && !span.iter().any(|c| *c == '<' || *c == '>');
    (sound && !follows_word).then_some(close)
}

/// The body between the Project Gutenberg markers, and whatever the header
/// block above them said about the book.
fn strip_gutenberg(text: &str) -> (&str, BookMeta) {
    let mut start = 0;
    let mut end = text.len();
    let mut header = None;

    let mut offset = 0;
    for line in text.lines() {
        let next = (offset + line.len() + 1).min(text.len());
        if header.is_none() {
            if is_start_marker(line) {
                header = Some(&text[..offset]);
                start = next;
            }
        } else if is_end_marker(line) {
            end = offset;
            break;
        }
        offset = next;
    }

    let meta = header.map(gutenberg_meta).unwrap_or_default();
    (text.get(start..end).unwrap_or(text), meta)
}

fn is_start_marker(line: &str) -> bool {
    let upper = line.to_uppercase();
    (line.starts_with("***") && upper.contains("START OF") && upper.contains("PROJECT GUTENBERG"))
        || upper.contains("*END*THE SMALL PRINT")
}

fn is_end_marker(line: &str) -> bool {
    let upper = line.trim().to_uppercase();
    if !upper.contains("PROJECT GUTENBERG") {
        return false;
    }
    (line.starts_with("***") && upper.contains("END OF")) || upper.starts_with("END OF")
}

fn gutenberg_meta(header: &str) -> BookMeta {
    let mut meta = BookMeta::default();
    let lines: Vec<&str> = header.lines().collect();
    for (index, line) in lines.iter().enumerate() {
        let Some((field, value)) = line.split_once(": ") else {
            continue;
        };
        if field.is_empty() || !field.chars().all(|c| c.is_alphabetic() || c == ' ') {
            continue;
        }
        let mut value = value.trim().to_string();
        for continuation in &lines[index + 1..] {
            let wrapped = continuation.starts_with([' ', '\t'])
                && !continuation.trim().is_empty()
                && continuation.split_once(": ").is_none();
            if !wrapped {
                break;
            }
            value.push(' ');
            value.push_str(continuation.trim());
        }
        if value.is_empty() {
            continue;
        }
        match field.trim().to_lowercase().as_str() {
            "title" if meta.title.is_empty() => meta.title = value,
            "author" => meta.authors.push(value),
            "language" if meta.language.is_none() => meta.language = language_tag(&value),
            _ => {}
        }
    }
    meta
}

/// Gutenberg records the language by name. Anything not listed stays `None`,
/// which the reading page reads as "do not hyphenate".
fn language_tag(name: &str) -> Option<String> {
    #[rustfmt::skip]
    const TAGS: [(&str, &str); 24] = [
        ("english", "en"), ("french", "fr"), ("german", "de"), ("spanish", "es"),
        ("italian", "it"), ("portuguese", "pt"), ("dutch", "nl"), ("russian", "ru"),
        ("polish", "pl"), ("latin", "la"), ("greek", "el"), ("swedish", "sv"),
        ("danish", "da"), ("norwegian", "no"), ("finnish", "fi"), ("czech", "cs"),
        ("hungarian", "hu"), ("chinese", "zh"), ("japanese", "ja"), ("catalan", "ca"),
        ("welsh", "cy"), ("irish", "ga"), ("esperanto", "eo"), ("hebrew", "he"),
    ];
    let name = name.trim().to_lowercase();
    TAGS.iter()
        .find(|(label, _)| *label == name)
        .map(|(_, tag)| (*tag).to_string())
}

/// Whether the material before the first heading is a title page rather than
/// the opening of the book: short, and holding no wrapped prose.
fn is_front_matter(blocks: &[Vec<&str>]) -> bool {
    if blocks.is_empty() {
        return false;
    }
    let length: usize = blocks
        .iter()
        .flatten()
        .map(|l| l.trim().chars().count())
        .sum();
    length <= FRONT_MATTER_CHARS && blocks.iter().all(|b| !matches!(kind(b), Kind::Prose))
}

/// A title page names the book. Read it only when nothing better has.
fn adopt_front_matter(blocks: &[Vec<&str>], meta: &mut BookMeta) {
    let lines: Vec<&str> = blocks.iter().flatten().map(|l| l.trim()).collect();
    if meta.title.is_empty() {
        if let Some(title) = lines.iter().find(|l| is_title_line(l)) {
            meta.title = (*title).to_string();
        }
    }
    if meta.authors.is_empty() {
        let byline = lines.iter().find_map(|l| {
            l.strip_prefix("by ")
                .or_else(|| l.strip_prefix("By "))
                .or_else(|| l.strip_prefix("BY "))
        });
        if let Some(name) = byline.map(str::trim) {
            if !name.is_empty() && name.chars().count() <= 60 {
                meta.authors.push(name.to_string());
            }
        }
    }
}

fn is_title_line(line: &str) -> bool {
    let lower = line.to_lowercase();
    (2..=80).contains(&line.chars().count())
        && !line.starts_with('[')
        && !lower.starts_with("by ")
        && !matches!(lower.as_str(), "contents" | "table of contents")
}

#[cfg(test)]
mod tests {
    use super::*;

    const ALICE: &[u8] = include_bytes!("../../tests/fixtures/alice.txt");

    fn alice() -> ParsedBook {
        parse(ALICE, "alice.txt").expect("the fixture parses")
    }

    fn text(book: &ParsedBook) -> String {
        book.chapters
            .iter()
            .map(|c| sanitize::text_of(&c.html))
            .collect::<Vec<_>>()
            .join(" ")
    }

    #[test]
    fn alice_has_twelve_chapters() {
        let book = alice();
        assert_eq!(book.chapters.len(), 12);
        assert_eq!(
            book.chapters[0].title.as_deref(),
            Some("CHAPTER I. Down the Rabbit-Hole")
        );
        assert_eq!(
            book.chapters[11].title.as_deref(),
            Some("CHAPTER XII. Alice\u{2019}s Evidence")
        );
    }

    #[test]
    fn the_gutenberg_boilerplate_is_gone() {
        let book = alice();
        let text = text(&book);
        for boilerplate in [
            "PROJECT GUTENBERG",
            "Project Gutenberg",
            "gutenberg.org",
            "Release date",
            "START OF THE",
            "Literary Archive Foundation",
            "Michael S. Hart",
            "redistribut",
        ] {
            assert!(!text.contains(boilerplate), "{boilerplate} survived");
        }
        assert!(text.contains("Alice was beginning to get very tired"));
        assert!(text.ends_with("the happy summer days. THE END"));
    }

    #[test]
    fn the_title_page_and_contents_listing_are_not_a_chapter() {
        let book = alice();
        let first = sanitize::text_of(&book.chapters[0].html);
        assert!(first.starts_with("CHAPTER I. Down the Rabbit-Hole"));
        assert!(!text(&book).contains("MILLENNIUM FULCRUM"));
    }

    #[test]
    fn the_gutenberg_header_supplies_the_metadata() {
        let book = alice();
        assert_eq!(book.meta.title, "Alice's Adventures in Wonderland");
        assert_eq!(book.meta.authors, vec!["Lewis Carroll"]);
        assert_eq!(book.meta.language.as_deref(), Some("en"));
    }

    #[test]
    fn the_toc_is_flat_and_points_at_every_chapter() {
        let book = alice();
        assert_eq!(book.toc.len(), 12);
        for (index, entry) in book.toc.iter().enumerate() {
            assert_eq!(entry.chapter, index);
            assert!(entry.children.is_empty());
            assert_eq!(
                Some(entry.title.as_str()),
                book.chapters[index].title.as_deref()
            );
        }
    }

    #[test]
    fn wrapped_lines_become_one_paragraph_and_blank_lines_separate_them() {
        let book = parse(
            b"One line of prose, wrapped across two lines the way a text file wraps\nprose that is long.\n\nA second paragraph, also long enough that it cannot be a line of verse.\n",
            "x.txt",
        )
        .expect("parses");
        assert_eq!(book.chapters.len(), 1);
        assert_eq!(
            book.chapters[0].html,
            "<p>One line of prose, wrapped across two lines the way a text file wraps prose that is long.</p>\
             <p>A second paragraph, also long enough that it cannot be a line of verse.</p>"
        );
    }

    #[test]
    fn a_run_of_spaces_is_not_a_paragraph() {
        let book = parse(b"One.\n   \n   \nTwo.\n", "x.txt").expect("parses");
        assert_eq!(book.chapters[0].html, "<p>One.</p><p>Two.</p>");
    }

    #[test]
    fn short_lines_keep_their_breaks() {
        let source = b"Prose that runs on and on and on until it is long enough to be prose, truly.\n\nHow doth the little crocodile\n    Improve his shining tail,\n";
        let book = parse(source, "x.txt").expect("parses");
        let html = &book.chapters[0].html;
        assert!(
            html.contains("crocodile<br>Improve his shining tail,"),
            "{html}"
        );
        assert!(!html.contains("truly.<br>"), "{html}");
    }

    #[test]
    fn an_indented_block_is_a_quotation() {
        let source = b"An ordinary paragraph, long enough that nobody could mistake it for verse.\n\n     A quoted passage, also long enough that nobody could mistake it for\n     verse or for a title of any kind at all.\n";
        let book = parse(source, "x.txt").expect("parses");
        let html = &book.chapters[0].html;
        assert!(
            html.contains("<blockquote><p>A quoted passage, also long enough that nobody could mistake it for verse or for a title of any kind at all.</p></blockquote>"),
            "{html}"
        );
    }

    #[test]
    fn markup_in_the_text_is_escaped() {
        let book =
            parse(b"He wrote <script>alert(1)</script> & meant it.\n", "x.txt").expect("parses");
        assert_eq!(
            book.chapters[0].html,
            "<p>He wrote &lt;script&gt;alert(1)&lt;/script&gt; &amp; meant it.</p>"
        );
        assert_eq!(
            sanitize::text_of(&book.chapters[0].html),
            "He wrote <script>alert(1)</script> & meant it."
        );
    }

    #[test]
    fn underscores_mark_emphasis_but_not_identifiers() {
        let book = parse(
            b"There was nothing so _very_ remarkable in read_to_end at all.\n",
            "x.txt",
        )
        .expect("parses");
        let html = &book.chapters[0].html;
        assert!(html.contains("so <em>very</em> remarkable"), "{html}");
        assert!(html.contains("read_to_end"), "{html}");
    }

    #[test]
    fn roman_numerals_alone_are_headings() {
        let source = b"I.\n\nThe first part, set at length so that it is unmistakably prose and not a title.\n\nII.\n\nThe second part, set at length so that it is unmistakably prose and not a title.\n";
        let book = parse(source, "x.txt").expect("parses");
        assert_eq!(book.chapters.len(), 2);
        assert_eq!(book.chapters[0].title.as_deref(), Some("I."));
        assert_eq!(book.chapters[1].title.as_deref(), Some("II."));
    }

    #[test]
    fn shouted_lines_are_headings_when_nothing_stronger_is_present() {
        let source = b"THE FIRST DAY\n\nIt rained, and it went on raining, and nobody minded it at all that day.\n\nTHE SECOND DAY\n\nIt did not rain, and everybody minded that a very great deal more.\n";
        let book = parse(source, "x.txt").expect("parses");
        assert_eq!(book.chapters.len(), 2);
        assert_eq!(book.chapters[0].title.as_deref(), Some("THE FIRST DAY"));
    }

    #[test]
    fn a_shouted_line_beside_real_chapters_is_only_text() {
        let source = b"CHAPTER 1\n\nThe first part, set at length so that it is unmistakably prose and not a title.\n\nSHE NEVER CAME BACK\n\nAnd the first part went on, still at the length that makes it plainly prose.\n\nCHAPTER 2\n\nThe second part, set at length so that it is unmistakably prose and not a title.\n";
        let book = parse(source, "x.txt").expect("parses");
        assert_eq!(book.chapters.len(), 2);
        assert_eq!(book.chapters[0].title.as_deref(), Some("CHAPTER 1"));
        assert!(book.chapters[0].html.contains("<p>SHE NEVER CAME BACK</p>"));
    }

    #[test]
    fn a_cyrillic_windows_1251_file_is_decoded_and_divided() {
        let source = "ГЛАВА 1\n\nОн шёл по улице и думал о том, что всё это когда-нибудь кончится, и не жалел.\n\nГЛАВА 2\n\nОна шла навстречу и думала ровно о том же самом, слово в слово, и не жалела.\n";
        let (bytes, _, had_errors) = encoding_rs::WINDOWS_1251.encode(source);
        assert!(!had_errors);
        let book = parse(&bytes, "kniga.txt").expect("parses");
        assert_eq!(book.chapters.len(), 2);
        assert_eq!(book.chapters[0].title.as_deref(), Some("ГЛАВА 1"));
        assert!(sanitize::text_of(&book.chapters[1].html).contains("слово в слово"));
    }

    #[test]
    fn a_title_page_names_a_book_that_has_no_other_name() {
        let source = b"The Shape of Things\n\nby A. Nother\n\nCHAPTER I\n\nThe first part, set at length so that it is unmistakably prose and not a title.\n\nCHAPTER II\n\nThe second part, set at length so that it is unmistakably prose and not a title.\n";
        let book = parse(source, "shape.txt").expect("parses");
        assert_eq!(book.meta.title, "The Shape of Things");
        assert_eq!(book.meta.authors, vec!["A. Nother"]);
        assert_eq!(book.chapters.len(), 2);
    }

    #[test]
    fn a_preface_without_a_heading_stays_in_the_book() {
        let source = b"This preface is long enough to be prose, and it is wrapped the way a\ntext file wraps prose, so it cannot be mistaken for a title page at all.\n\nCHAPTER I\n\nThe first part, set at length so that it is unmistakably prose and not a title.\n\nCHAPTER II\n\nThe second part, set at length so that it is unmistakably prose and not a title.\n";
        let book = parse(source, "x.txt").expect("parses");
        assert_eq!(book.chapters.len(), 3);
        assert_eq!(book.chapters[0].title, None);
        assert!(book.chapters[0]
            .html
            .contains("This preface is long enough"));
        assert_eq!(book.toc.len(), 2);
        assert_eq!(book.toc[0].chapter, 1);
    }

    #[test]
    fn a_contents_listing_never_becomes_chapters() {
        let source = b"Contents\n\n CHAPTER I.   The first\n CHAPTER II.  The second\n\nCHAPTER I.\nThe first\n\nThe first part, set at length so that it is unmistakably prose and not a title.\n\nCHAPTER II.\nThe second\n\nThe second part, set at length so that it is unmistakably prose and not a title.\n";
        let book = parse(source, "x.txt").expect("parses");
        assert_eq!(book.chapters.len(), 2);
        assert_eq!(
            book.chapters[0].title.as_deref(),
            Some("CHAPTER I. The first")
        );
    }

    #[test]
    fn crlf_and_form_feeds_are_line_endings() {
        let book = parse(b"One.\r\n\r\nTwo.\r\n\x0c\r\nThree.\r\n", "x.txt").expect("parses");
        assert_eq!(book.chapters[0].html, "<p>One.</p><p>Two.</p><p>Three.</p>");
    }

    #[test]
    fn a_file_with_no_text_is_an_error() {
        assert!(parse(b"", "x.txt").is_err());
        assert!(parse(b"   \n\n \t \n", "x.txt").is_err());
    }

    #[test]
    fn odd_input_does_not_panic() {
        for input in [
            &b"\xff\xfe\x00"[..],
            &b"\x00\x00\x00\x00"[..],
            &b"_"[..],
            &b"____"[..],
            &b"_\xd0"[..],
            &b"*** START OF THE PROJECT GUTENBERG EBOOK X ***"[..],
            &b"*** END OF THE PROJECT GUTENBERG EBOOK X ***"[..],
            &b"Title:\nAuthor:\n*** START OF THIS PROJECT GUTENBERG EBOOK ***\nx"[..],
            &b"MMMMMMMMMMMMMMMMMMMM"[..],
            "ГЛАВА".as_bytes(),
        ] {
            let _ = parse(input, "x.txt");
        }
    }

    #[test]
    fn roman_numerals_are_read_only_in_canonical_form() {
        assert!(is_roman("I"));
        assert!(is_roman("IV"));
        assert!(is_roman("XII"));
        assert!(is_roman("MIX"));
        assert!(!is_roman("DIM"));
        assert!(!is_roman("IIII"));
        assert!(!is_roman("VV"));
        assert!(!is_roman("ALICE"));
        assert!(!is_roman(""));
    }
}
