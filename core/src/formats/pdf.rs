//! PDF parsing.
//!
//! Text extraction only — Rubric reflows prose, it does not render fixed
//! pages. Scanned PDFs with no text layer must fail clearly rather than
//! producing an empty book.
//!
//! See the contract in [`super`] — it is binding, not advisory.

use std::collections::HashMap;

use crate::model::{BookMeta, Chapter, Format, ParsedBook, TocEntry};
use crate::sanitize;
use crate::{Error, Result};

const FORMAT: &str = "PDF";

/// Characters of text per page below which the file is a photograph of a book
/// rather than a book: a scan carries a few stray marks of OCR noise at most.
const SCAN_THRESHOLD: usize = 24;

/// Longest paragraph that can be a heading.
const HEADING_WIDTH: usize = 70;

/// How far into a page a running head or foot can sit.
const EDGE_LINES: usize = 2;

/// Parse a PDF file into the normalised model.
///
/// `source_name` is the original filename or the last path segment of the URL;
/// use it only as a fallback title.
pub fn parse(bytes: &[u8], source_name: &str) -> Result<ParsedBook> {
    assemble(&extract(bytes)?, source_name)
}

/// pdf-extract indexes into its own tables while decoding fonts and content
/// streams, and a damaged file can walk it off the end of one. A book is not
/// worth the process, so the unwind stops here and becomes an error like any
/// other. The panic itself still reaches stderr; the default hook is global
/// state and not a library's to replace.
fn extract(bytes: &[u8]) -> Result<Vec<String>> {
    match std::panic::catch_unwind(|| pdf_extract::extract_text_from_mem_by_pages(bytes)) {
        Ok(Ok(pages)) => Ok(pages),
        Ok(Err(error)) => Err(read_error(&error)),
        Err(_) => Err(Error::malformed(FORMAT, "its text could not be read out")),
    }
}

fn read_error(error: &pdf_extract::OutputError) -> Error {
    let detail = error.to_string().to_lowercase();
    if detail.contains("encrypt") || detail.contains("decrypt") || detail.contains("password") {
        Error::Drm
    } else {
        Error::malformed(FORMAT, "its text could not be read out")
    }
}

fn assemble(pages: &[String], source_name: &str) -> Result<ParsedBook> {
    let mut pages: Vec<Vec<String>> = pages
        .iter()
        .map(|page| page.lines().map(|l| l.trim_end().to_string()).collect())
        .collect();
    drop_furniture(&mut pages);

    let paragraphs = paragraphs(&pages);
    let letters: usize = paragraphs
        .iter()
        .map(|p| p.chars().filter(|c| !c.is_whitespace()).count())
        .sum();
    if letters < SCAN_THRESHOLD * 2 || letters / pages.len().max(1) < SCAN_THRESHOLD {
        return Err(Error::Unsupported(FORMAT));
    }

    let headings = headings(&paragraphs);
    let mut chapters = Vec::new();
    let mut toc = Vec::new();

    let opening = headings.first().copied().unwrap_or(paragraphs.len());
    if opening > 0 {
        chapters.push(chapter(0, None, &paragraphs[..opening]));
    }
    for (index, start) in headings.iter().enumerate() {
        let until = headings.get(index + 1).copied().unwrap_or(paragraphs.len());
        let title = paragraphs[*start].clone();
        toc.push(TocEntry {
            title: title.clone(),
            chapter: chapters.len(),
            anchor: None,
            children: Vec::new(),
        });
        chapters.push(chapter(
            chapters.len(),
            Some(title),
            &paragraphs[*start + 1..until],
        ));
    }

    Ok(ParsedBook {
        meta: BookMeta {
            title: super::title_from_filename(source_name),
            ..BookMeta::default()
        },
        format: Format::Pdf,
        chapters,
        toc,
        cover: None,
        resources: Vec::new(),
    })
}

fn chapter(index: usize, title: Option<String>, paragraphs: &[String]) -> Chapter {
    let mut html = String::new();
    if let Some(title) = &title {
        html.push_str("<h2>");
        html.push_str(&escape(title));
        html.push_str("</h2>");
    }
    for paragraph in paragraphs {
        html.push_str("<p>");
        html.push_str(&escape(paragraph));
        html.push_str("</p>");
    }
    Chapter {
        id: (index + 1).to_string(),
        title,
        html: sanitize::clean_fragment(&html),
    }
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

/// Running heads, running feet and folios: the lines a printer put at the edge
/// of every page, which a reflowed text must not repeat.
fn drop_furniture(pages: &mut [Vec<String>]) {
    let count = pages.len();
    // Furniture is set narrower than the measure. Without this a book whose
    // pages happen to open alike, or a short one, loses its prose instead.
    let widest = measure(pages) * 3 / 4;
    let candidate =
        |line: &String| !line.trim().is_empty() && line.trim().chars().count() <= widest;

    let mut seen: HashMap<String, usize> = HashMap::new();
    for page in pages.iter() {
        let mut counted: Vec<String> = Vec::new();
        for index in edges(page) {
            if !candidate(&page[index]) {
                continue;
            }
            let key = signature(&page[index]);
            if !key.is_empty() && !counted.contains(&key) {
                counted.push(key.clone());
                *seen.entry(key).or_default() += 1;
            }
        }
    }

    for page in pages.iter_mut() {
        for index in edges(page) {
            if !candidate(&page[index]) {
                continue;
            }
            let line = &page[index];
            let repeated = count >= 3 && seen.get(&signature(line)).is_some_and(|n| n * 2 > count);
            if repeated || (count >= 2 && is_folio(line)) {
                page[index] = String::new();
            }
        }
    }
}

/// The lines near the top and the bottom of a page, where furniture lives.
fn edges(page: &[String]) -> Vec<usize> {
    let filled: Vec<usize> = page
        .iter()
        .enumerate()
        .filter(|(_, line)| !line.trim().is_empty())
        .map(|(index, _)| index)
        .collect();
    let head = filled.iter().take(EDGE_LINES);
    let foot = filled.iter().rev().take(EDGE_LINES);
    let mut out: Vec<usize> = head.chain(foot).copied().collect();
    out.sort_unstable();
    out.dedup();
    out
}

/// A line stripped down to what stays the same from page to page: the folio
/// changes, the running head does not.
fn signature(line: &str) -> String {
    let mut out = String::new();
    let mut digits = false;
    for ch in line.trim().chars() {
        if ch.is_ascii_digit() {
            if !digits {
                out.push('#');
            }
            digits = true;
            continue;
        }
        digits = false;
        if ch.is_whitespace() {
            if !out.ends_with(' ') {
                out.push(' ');
            }
        } else {
            out.extend(ch.to_lowercase());
        }
    }
    out.trim().to_string()
}

fn is_folio(line: &str) -> bool {
    let core = line
        .trim()
        .trim_matches(|c: char| !c.is_alphanumeric())
        .trim();
    if core.is_empty() || core.chars().count() > 12 {
        return false;
    }
    let bare = core
        .strip_prefix("Page ")
        .or_else(|| core.strip_prefix("page "))
        .unwrap_or(core)
        .trim();
    bare.chars().all(|c| c.is_ascii_digit()) || super::txt::heading_tier(bare) == Some(2)
}

/// Put the lines of every page back into paragraphs.
///
/// A line ending mid-sentence continues on the next one, across a page break
/// as readily as within a page; a blank line always ends a paragraph, and so
/// does a line that finishes a sentence short of the measure.
fn paragraphs(pages: &[Vec<String>]) -> Vec<String> {
    let measure = measure(pages);
    let mut out: Vec<String> = Vec::new();
    let mut previous: Option<&str> = None;

    for line in pages.iter().flatten() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            previous = None;
            continue;
        }
        match (out.last_mut(), previous) {
            (Some(paragraph), Some(before)) if !divides(before, line, measure) => {
                join(paragraph, trimmed);
            }
            _ => out.push(trimmed.to_string()),
        }
        previous = Some(line);
    }
    out
}

/// The length of a full line, taken high enough up the distribution that the
/// short last line of every paragraph does not drag it down.
fn measure(pages: &[Vec<String>]) -> usize {
    let mut lengths: Vec<usize> = pages
        .iter()
        .flatten()
        .map(|line| line.trim().chars().count())
        .filter(|length| *length > 0)
        .collect();
    if lengths.is_empty() {
        return 0;
    }
    lengths.sort_unstable();
    lengths[lengths.len() * 3 / 4]
}

fn divides(previous: &str, next: &str, measure: usize) -> bool {
    let indented = next.starts_with("  ") || next.starts_with('\t');
    let ends_sentence = previous
        .trim_end()
        .chars()
        .next_back()
        .is_some_and(|c| matches!(c, '.' | '!' | '?' | '\u{201D}' | '\u{2019}' | '"'));
    let short = previous.trim().chars().count() * 10 < measure * 9;
    ends_sentence && (short || indented)
}

fn join(previous: &mut String, next: &str) {
    let hyphenated = previous.ends_with(['-', '\u{2010}'])
        && previous
            .chars()
            .nth_back(1)
            .is_some_and(|c| c.is_alphabetic())
        && next.chars().next().is_some_and(|c| c.is_lowercase());
    if hyphenated {
        previous.pop();
        previous.push_str(next);
    } else {
        previous.push(' ');
        previous.push_str(next);
    }
}

/// Paragraph indices that read as chapter openings.
///
/// Only the two strongest kinds count. An upper-case line in a PDF is as often
/// a caption or a piece of furniture that survived the trim as it is a title,
/// and splitting a book on those is worse than not splitting it at all.
fn headings(paragraphs: &[String]) -> Vec<usize> {
    let candidates: Vec<(usize, u8)> = paragraphs
        .iter()
        .enumerate()
        .filter(|(_, p)| p.chars().count() <= HEADING_WIDTH)
        .filter_map(|(index, p)| super::txt::heading_tier(p).map(|tier| (index, tier)))
        .filter(|(_, tier)| *tier <= 2)
        .collect();

    let count = |tier: u8| candidates.iter().filter(|(_, t)| *t == tier).count();
    match (1..=2u8).find(|tier| count(*tier) >= 2) {
        Some(tier) => candidates
            .iter()
            .filter(|(_, t)| *t == tier)
            .map(|(index, _)| *index)
            .collect(),
        None => Vec::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pages(pages: &[&str]) -> Vec<String> {
        pages.iter().map(|p| (*p).to_string()).collect()
    }

    /// A PDF holding one uncompressed content stream per page, each drawing
    /// its lines with a base-14 font. Enough of the format for pdf-extract to
    /// find text in, and no more.
    fn document(pages: &[&[&str]]) -> Vec<u8> {
        let mut objects: Vec<String> = Vec::new();
        let first_page = 4;
        let kids: Vec<String> = (0..pages.len())
            .map(|index| format!("{} 0 R", first_page + index * 2))
            .collect();

        objects.push("<< /Type /Catalog /Pages 2 0 R >>".to_string());
        objects.push(format!(
            "<< /Type /Pages /Kids [{}] /Count {} >>",
            kids.join(" "),
            pages.len()
        ));
        objects.push("<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_string());

        for (index, lines) in pages.iter().enumerate() {
            let contents = first_page + index * 2 + 1;
            objects.push(format!(
                "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] \
                 /Resources << /Font << /F1 3 0 R >> >> /Contents {contents} 0 R >>"
            ));
            let mut stream = String::from("BT /F1 12 Tf 72 720 Td 14 TL\n");
            for line in *lines {
                let escaped = line
                    .replace('\\', r"\\")
                    .replace('(', r"\(")
                    .replace(')', r"\)");
                stream.push_str(&format!("({escaped}) Tj T*\n"));
            }
            stream.push_str("ET\n");
            objects.push(format!(
                "<< /Length {} >>\nstream\n{stream}endstream",
                stream.len()
            ));
        }

        let mut out = String::from("%PDF-1.4\n");
        let mut offsets = Vec::new();
        for (index, object) in objects.iter().enumerate() {
            offsets.push(out.len());
            out.push_str(&format!("{} 0 obj\n{object}\nendobj\n", index + 1));
        }
        let xref = out.len();
        out.push_str(&format!("xref\n0 {}\n", objects.len() + 1));
        out.push_str("0000000000 65535 f \n");
        for offset in &offsets {
            out.push_str(&format!("{offset:010} 00000 n \n"));
        }
        out.push_str(&format!(
            "trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n",
            objects.len() + 1
        ));
        out.into_bytes()
    }

    #[test]
    fn a_real_pdf_is_read_end_to_end() {
        let bytes = document(&[
            &[
                "Alice was beginning to get very tired of sitting",
                "by her sister.",
            ],
            &["There was nothing so remarkable in that."],
        ]);
        let book = parse(&bytes, "alice.pdf").expect("the document parses");
        assert_eq!(book.meta.title, "alice");
        assert_eq!(book.format, Format::Pdf);
        let text = sanitize::text_of(&book.chapters[0].html);
        assert!(
            text.contains("Alice was beginning to get very tired"),
            "{text}"
        );
        assert!(text.contains("nothing so remarkable"), "{text}");
    }

    #[test]
    fn a_pdf_with_no_text_layer_is_reported_as_unsupported() {
        let bytes = document(&[&[""], &[""], &[""]]);
        match parse(&bytes, "scan.pdf") {
            Err(Error::Unsupported("PDF")) => {}
            other => panic!("expected an unsupported PDF, got {other:?}"),
        }
    }

    #[test]
    fn a_file_that_is_not_a_pdf_is_an_error_and_not_a_panic() {
        for bytes in [
            &b""[..],
            &b"%PDF-1.4\n"[..],
            &b"%PDF-1.4\ntrailer\n<< /Root 9 0 R >>\n%%EOF"[..],
            &[0xFF; 64][..],
            &b"%PDF-1.7\n1 0 obj\n<< /Type /Catalog /Pages 1 0 R >>\nendobj\n"[..],
        ] {
            assert!(parse(bytes, "x.pdf").is_err());
        }
    }

    #[test]
    fn a_truncated_pdf_is_an_error_and_not_a_panic() {
        let bytes = document(&[&["Some text on a page, long enough to count as prose."]]);
        for cut in [8, 40, 100, bytes.len() / 2, bytes.len() - 10] {
            let _ = parse(&bytes[..cut.min(bytes.len())], "x.pdf");
        }
    }

    #[test]
    fn lines_ending_mid_sentence_are_joined() {
        let book = assemble(
            &pages(&[
                "The rabbit-hole went straight on like a tunnel for some way, and\nthen dipped suddenly down, so suddenly that Alice had not a moment\nto think about stopping herself.\n",
            ]),
            "x.pdf",
        )
        .expect("assembles");
        let text = sanitize::text_of(&book.chapters[0].html);
        assert_eq!(
            text,
            "The rabbit-hole went straight on like a tunnel for some way, and then dipped \
             suddenly down, so suddenly that Alice had not a moment to think about stopping \
             herself."
        );
    }

    #[test]
    fn blank_lines_stay_paragraph_breaks() {
        let book = assemble(
            &pages(&[
                "The first paragraph runs to the end of its measure and stops here.\n\nThe second paragraph begins after a blank line and runs on likewise.\n",
            ]),
            "x.pdf",
        )
        .expect("assembles");
        assert_eq!(book.chapters[0].html.matches("<p>").count(), 2);
    }

    #[test]
    fn a_sentence_ending_short_of_the_measure_ends_the_paragraph() {
        let book = assemble(
            &pages(&[
                "The first paragraph runs to the end of its measure and carries on\nfor a second full line before it stops.\nThe next paragraph begins here and also runs to the full measure of\nthe page before it is done.\n",
            ]),
            "x.pdf",
        )
        .expect("assembles");
        let html = &book.chapters[0].html;
        assert_eq!(html.matches("<p>").count(), 2, "{html}");
        assert!(html.contains("<p>The next paragraph begins here"), "{html}");
    }

    #[test]
    fn a_word_broken_across_lines_is_put_back_together() {
        let book = assemble(
            &pages(&[
                "She was considering in her own mind whether the pleasure of mak-\ning a daisy-chain would be worth the trouble of getting up and pick-\ning the daisies, which it was not.\n",
            ]),
            "x.pdf",
        )
        .expect("assembles");
        let text = sanitize::text_of(&book.chapters[0].html);
        assert!(
            text.contains("the pleasure of making a daisy-chain"),
            "{text}"
        );
        assert!(
            text.contains("getting up and picking the daisies"),
            "{text}"
        );
        assert!(!text.contains("mak-"), "{text}");
    }

    #[test]
    fn a_paragraph_continues_across_a_page_break() {
        let book = assemble(
            &pages(&[
                "In another moment down went Alice after it, never once considering\nhow in the world she was\n",
                "to get out again, which was a question she had not thought to ask\nherself at all.\n",
            ]),
            "x.pdf",
        )
        .expect("assembles");
        let html = &book.chapters[0].html;
        assert_eq!(html.matches("<p>").count(), 1, "{html}");
        assert!(sanitize::text_of(html).contains("she was to get out again"));
    }

    /// Six lines set to a steady measure, as a printed page would be.
    const BODY: &str = "\
Alice was beginning to get very tired of sitting by her sister on
the bank, and of having nothing whatever to do: once or twice she
had peeped into the book her sister was reading, but it held no
pictures or conversations in it at all, and so she wondered what
the use of a book could possibly be without any pictures in it,
or any conversations of the kind that she herself preferred.";

    #[test]
    fn running_heads_and_folios_are_dropped() {
        let source: Vec<String> = (1..=6)
            .map(|folio| format!("ALICE IN WONDERLAND\n\n{BODY}\n\n{folio}\n"))
            .collect();
        let book = assemble(&source, "x.pdf").expect("assembles");
        let text = sanitize::text_of(&book.chapters[0].html);
        assert!(!text.contains("ALICE IN WONDERLAND"), "{text}");
        assert!(!text.chars().any(|c| c.is_ascii_digit()), "{text}");
        assert!(text.contains("Alice was beginning to get very tired"));
    }

    #[test]
    fn a_running_head_carrying_the_folio_is_dropped_too() {
        let source: Vec<String> = (1..=6)
            .map(|folio| format!("{folio}    THE MOCK TURTLE'S STORY\n\n{BODY}\n"))
            .collect();
        let book = assemble(&source, "x.pdf").expect("assembles");
        let text = sanitize::text_of(&book.chapters[0].html);
        assert!(!text.contains("MOCK TURTLE"), "{text}");
        assert!(text.contains("Alice was beginning to get very tired"));
    }

    #[test]
    fn a_line_that_appears_on_one_page_only_is_kept() {
        let mut source: Vec<String> = (1..=5).map(|_| format!("{BODY}\n")).collect();
        source.push(format!("A DEDICATION\n\n{BODY}\n"));
        let book = assemble(&source, "x.pdf").expect("assembles");
        assert!(sanitize::text_of(&book.chapters[0].html).contains("A DEDICATION"));
    }

    #[test]
    fn labelled_headings_divide_the_book() {
        let body = "The prose of this chapter runs to the full measure of the column\nand continues for a second line before it ends.\n";
        let source = pages(&[&format!("CHAPTER I\n\n{body}\n\nCHAPTER II\n\n{body}")]);
        let book = assemble(&source, "x.pdf").expect("assembles");
        assert_eq!(book.chapters.len(), 2);
        assert_eq!(book.chapters[0].title.as_deref(), Some("CHAPTER I"));
        assert_eq!(book.toc.len(), 2);
        assert_eq!(book.toc[1].chapter, 1);
    }

    #[test]
    fn a_pdf_with_no_headings_is_one_chapter() {
        let body = "The prose of this page runs to the full measure of the column here\nand continues for a second line before it ends.\n";
        let book = assemble(&pages(&[body]), "x.pdf").expect("assembles");
        assert_eq!(book.chapters.len(), 1);
        assert_eq!(book.chapters[0].title, None);
        assert!(book.toc.is_empty());
    }

    #[test]
    fn extracted_text_is_escaped_before_it_becomes_html() {
        let book = assemble(
            &pages(&[
                "The formula a < b & c > d appears in <script>, which is a word here\nand nothing more than a word at that.\n",
            ]),
            "x.pdf",
        )
        .expect("assembles");
        let html = &book.chapters[0].html;
        assert!(!html.contains("<script>"), "{html}");
        assert!(html.contains("&lt;script&gt;"), "{html}");
        assert!(sanitize::text_of(html).contains("a < b & c > d"));
    }

    #[test]
    fn a_page_of_stray_marks_is_a_scan_not_a_book() {
        let source = pages(&["a\n", "b\n", ".\n", "\n", "1\n"]);
        match assemble(&source, "scan.pdf") {
            Err(Error::Unsupported("PDF")) => {}
            other => panic!("expected an unsupported PDF, got {other:?}"),
        }
    }
}
