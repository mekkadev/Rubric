//! Format detection.
//!
//! Content first, filename last. Books arrive from the web with wrong or
//! missing extensions constantly — `?download=1`, `book.php`, `attachment` —
//! so the magic bytes are the truth and the name is only a hint.

use std::io::{Cursor, Read};

use crate::formats::cbz;
use crate::model::Format;

/// How much of a file we look at. Enough for a character-set guess to be worth
/// anything, small enough that detecting a 400 MB scan is still instant.
const SAMPLE: usize = 64 * 1024;

/// Identify a book by its bytes, using `name_hint` (a filename or URL segment)
/// only to break ties.
///
/// Signals to use, in order:
///
/// * `PK\x03\x04` plus a `mimetype` member reading `application/epub+zip`, or a
///   `META-INF/container.xml` member → [`Format::Epub`]
/// * a zip containing exactly one `.fb2` → [`Format::Fb2`]
/// * a zip whose members are overwhelmingly images → [`Format::Cbz`]
/// * `%PDF-` → [`Format::Pdf`]
/// * `BOOKMOBI` or `TEXtREAd` at offset 60 → [`Format::Mobi`]; the KF8 marker
///   → [`Format::Azw3`]
/// * an XML prologue with a `<FictionBook` root → [`Format::Fb2`]
/// * `<!DOCTYPE html` or `<html` early in the text → [`Format::Html`]
/// * otherwise, if the bytes decode as text, [`Format::Markdown`] when the
///   extension says so, else [`Format::Txt`]
/// * binary with no match → [`Format::Unknown`]
pub fn detect(bytes: &[u8], name_hint: &str) -> Format {
    let ext = extension_of(name_hint);
    let ext = ext.as_deref();

    if bytes.starts_with(b"PK\x03\x04") {
        return detect_zip(bytes, ext);
    }
    if is_pdf(bytes) {
        return Format::Pdf;
    }
    if let Some(format) = detect_palm(bytes, ext) {
        return format;
    }
    if !looks_textual(bytes) {
        return Format::Unknown;
    }

    let text = decode(&bytes[..bytes.len().min(SAMPLE)]);
    match first_element(&text) {
        Some(Root::HtmlDoctype) => return Format::Html,
        Some(Root::Element(name)) => {
            if name == "fictionbook" {
                return Format::Fb2;
            }
            if name == "html" || HTML_ELEMENTS.contains(&name.as_str()) {
                return Format::Html;
            }
            // Some other XML dialect. The extension is the only thing left
            // that can tell an FB2 with an odd root from a text file.
            if matches!(ext, Some("fb2" | "fb2z" | "fbz")) {
                return Format::Fb2;
            }
        }
        None => {}
    }

    match ext {
        Some(e) if Format::Html.extensions().contains(&e) => Format::Html,
        Some(e) if Format::Markdown.extensions().contains(&e) => Format::Markdown,
        Some(e) if Format::Fb2.extensions().contains(&e) => Format::Fb2,
        _ => Format::Txt,
    }
}

/// Whether a byte slice looks like text rather than a binary container. Used by
/// detection and by the import pipeline's "this is a web page, not a book"
/// check.
pub fn looks_textual(bytes: &[u8]) -> bool {
    if bytes.is_empty() {
        return false;
    }
    let sample = &bytes[..bytes.len().min(SAMPLE)];
    if sample.starts_with(b"\xEF\xBB\xBF")
        || sample.starts_with(b"\xFF\xFE")
        || sample.starts_with(b"\xFE\xFF")
    {
        return true;
    }
    if sample.contains(&0) {
        return false;
    }
    let control = sample
        .iter()
        .filter(|b| **b < 0x20 && !matches!(**b, b'\t' | b'\n' | b'\r' | 0x0C))
        .count();
    if control * 100 > sample.len() {
        return false;
    }
    // A wrong guess still decodes; a binary file decodes into replacement
    // characters, because no legacy encoding maps its byte sequences.
    let text = decode(sample);
    let total = text.chars().count();
    let bad = text.chars().filter(|c| *c == '\u{FFFD}').count();
    bad * 100 <= total
}

/// Decode a sample to text, guessing the encoding. Books predate UTF-8 by
/// decades and plenty of them are still KOI8-R or Windows-1251.
fn decode(bytes: &[u8]) -> String {
    let mut detector = chardetng::EncodingDetector::new(chardetng::Iso2022JpDetection::Deny);
    detector.feed(bytes, true);
    let encoding = detector.guess(None, chardetng::Utf8Detection::Allow);
    let (text, _, _) = encoding.decode(bytes);
    text.into_owned()
}

fn is_pdf(bytes: &[u8]) -> bool {
    let head = &bytes[..bytes.len().min(1024)];
    head.windows(5).any(|w| w == b"%PDF-")
}

fn detect_zip(bytes: &[u8], ext: Option<&str>) -> Format {
    // An EPUB is required to store `mimetype` first and uncompressed, so it
    // sits at a fixed offset and can be read without opening the archive.
    if bytes.len() >= 58 && &bytes[30..38] == b"mimetype" && &bytes[38..58] == EPUB_MIME.as_bytes()
    {
        return Format::Epub;
    }

    let Ok(mut zip) = zip::ZipArchive::new(Cursor::new(bytes)) else {
        return zip_by_name(ext);
    };
    let names: Vec<String> = zip.file_names().map(str::to_owned).collect();

    if names.iter().any(|n| n == "META-INF/container.xml") {
        return Format::Epub;
    }
    if let Some(name) = names.iter().find(|n| n.eq_ignore_ascii_case("mimetype")) {
        if let Ok(file) = zip.by_name(name) {
            let mut buffer = Vec::new();
            if file.take(64).read_to_end(&mut buffer).is_ok()
                && String::from_utf8_lossy(&buffer).trim() == EPUB_MIME
            {
                return Format::Epub;
            }
        }
    }
    if names
        .iter()
        .filter(|n| extension_of(n).as_deref() == Some("fb2"))
        .count()
        == 1
    {
        return Format::Fb2;
    }
    if is_comic(&names) {
        return Format::Cbz;
    }
    zip_by_name(ext)
}

/// A comic archive is a zip that is images and almost nothing else. The slack
/// is for what actually turns up alongside the pages: a `ComicInfo.xml`, a
/// stray readme. Anything with real non-image content is some other archive.
fn is_comic(names: &[String]) -> bool {
    let counted = names.iter().filter(|n| cbz::is_counted(n)).count();
    let pages = names.iter().filter(|n| cbz::is_page(n)).count();
    pages > 0 && pages * 10 >= counted * 9
}

const EPUB_MIME: &str = "application/epub+zip";

/// A zip we cannot place from the inside. The extension is a tie-break here in
/// the useful direction: a damaged EPUB should fail in the EPUB parser, which
/// can say what is wrong with it, rather than be called unreadable.
fn zip_by_name(ext: Option<&str>) -> Format {
    match ext {
        Some("epub") => Format::Epub,
        Some("fb2z" | "fbz" | "fb2") => Format::Fb2,
        Some("cbz") => Format::Cbz,
        _ => Format::Unknown,
    }
}

/// PalmDB container: MOBI, its ancestors, and KF8.
fn detect_palm(bytes: &[u8], ext: Option<&str>) -> Option<Format> {
    let kind = bytes.get(60..68)?;
    if kind == b"TEXtREAd" {
        return Some(Format::Mobi);
    }
    if kind != b"BOOKMOBI" {
        return None;
    }
    if mobi_version(bytes).is_some_and(|v| v >= 8) || has_kf8_part(bytes) {
        return Some(Format::Azw3);
    }
    if matches!(ext, Some("azw3" | "kf8")) {
        return Some(Format::Azw3);
    }
    Some(Format::Mobi)
}

/// File version from the MOBI header in record 0. Version 8 is KF8.
fn mobi_version(bytes: &[u8]) -> Option<u32> {
    let record0 = be_u32(bytes, 78)? as usize;
    let header = record0.checked_add(16)?;
    if bytes.get(header..header + 4)? != b"MOBI" {
        return None;
    }
    be_u32(bytes, header + 20)
}

/// A KF8 book distributed as a dual-format file keeps its MOBI 6 headers in
/// record 0 and hides the KF8 half behind a `BOUNDARY` record. It is an AZW3.
fn has_kf8_part(bytes: &[u8]) -> bool {
    let Some(boundary) = find(bytes, b"BOUNDARY") else {
        return false;
    };
    let mut at = boundary;
    while let Some(offset) = find(&bytes[at..], b"MOBI") {
        let header = at + offset;
        if be_u32(bytes, header + 20).is_some_and(|v| v == 8) {
            return true;
        }
        at = header + 4;
    }
    false
}

fn be_u32(bytes: &[u8], at: usize) -> Option<u32> {
    let field: [u8; 4] = bytes.get(at..at + 4)?.try_into().ok()?;
    Some(u32::from_be_bytes(field))
}

fn find(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    haystack.windows(needle.len()).position(|w| w == needle)
}

enum Root {
    Element(String),
    HtmlDoctype,
}

/// The first real element of a document, skipping an XML prologue, comments and
/// any doctype. Looking at the root rather than searching for `<html` anywhere
/// keeps a Markdown file that quotes some HTML from being called a web page.
fn first_element(text: &str) -> Option<Root> {
    let mut rest = text.get(..text.len().min(8192)).unwrap_or(text);
    loop {
        rest = rest.trim_start();
        let after = rest.strip_prefix('<')?;
        if let Some(comment) = after.strip_prefix("!--") {
            rest = &comment[comment.find("-->").map(|i| i + 3)?..];
            continue;
        }
        if let Some(declaration) = after.strip_prefix('!') {
            let end = declaration.find('>')?;
            let head = declaration[..end].to_ascii_lowercase();
            let mut words = head.split_whitespace();
            if words.next() == Some("doctype") && words.next() == Some("html") {
                return Some(Root::HtmlDoctype);
            }
            rest = &declaration[end + 1..];
            continue;
        }
        if let Some(instruction) = after.strip_prefix('?') {
            rest = &instruction[instruction.find('>').map(|i| i + 1)?..];
            continue;
        }
        if !after.starts_with(|c: char| c.is_ascii_alphabetic()) {
            return None;
        }
        let end = after
            .find(|c: char| c.is_whitespace() || c == '>' || c == '/')
            .unwrap_or(after.len());
        return Some(Root::Element(after[..end].to_ascii_lowercase()));
    }
}

/// Roots that only ever open a web page. A fragment saved without its `<html>`
/// wrapper is still HTML, and every one of these would be strange as the first
/// line of a plain text file.
const HTML_ELEMENTS: [&str; 8] = [
    "body", "center", "div", "font", "head", "link", "meta", "title",
];

/// Lowercased extension of a filename or URL segment, if it has a plausible
/// one.
fn extension_of(name_hint: &str) -> Option<String> {
    let path = name_hint.split(['?', '#']).next().unwrap_or(name_hint);
    let file = path.rsplit(['/', '\\']).next().unwrap_or(path);
    let (stem, ext) = file.rsplit_once('.')?;
    if stem.is_empty() || ext.is_empty() || ext.len() > 8 {
        return None;
    }
    if !ext.chars().all(|c| c.is_ascii_alphanumeric()) {
        return None;
    }
    Some(ext.to_ascii_lowercase())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    const ALICE_EPUB: &[u8] = include_bytes!("../tests/fixtures/alice.epub");
    const ALICE_TXT: &[u8] = include_bytes!("../tests/fixtures/alice.txt");

    /// A zip built member by member, so the tests do not depend on any file we
    /// did not write here.
    fn zip_of(members: &[(&str, &[u8])]) -> Vec<u8> {
        let options = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Stored);
        let mut writer = zip::ZipWriter::new(Cursor::new(Vec::new()));
        for (name, data) in members {
            writer
                .start_file(*name, options)
                .expect("zip member starts");
            writer.write_all(data).expect("zip member writes");
        }
        writer.finish().expect("zip finishes").into_inner()
    }

    fn palm(kind: &[u8], mobi_file_version: u32, tail: &[u8]) -> Vec<u8> {
        let record0 = 78 + 8;
        let mut out = vec![0u8; record0];
        out[0..8].copy_from_slice(b"a book\0\0");
        out[60..68].copy_from_slice(kind);
        out[76..78].copy_from_slice(&1u16.to_be_bytes());
        out[78..82].copy_from_slice(&(record0 as u32).to_be_bytes());
        out.extend_from_slice(&[0u8; 16]);
        out.extend_from_slice(b"MOBI");
        out.extend_from_slice(&[0u8; 16]);
        out.extend_from_slice(&mobi_file_version.to_be_bytes());
        out.extend_from_slice(tail);
        out
    }

    #[test]
    fn the_alice_fixtures_are_what_they_claim() {
        assert_eq!(detect(ALICE_EPUB, "alice.epub"), Format::Epub);
        assert_eq!(detect(ALICE_TXT, "alice.txt"), Format::Txt);
    }

    #[test]
    fn content_outranks_the_filename() {
        assert_eq!(detect(ALICE_EPUB, "download.php?id=7"), Format::Epub);
        assert_eq!(detect(ALICE_EPUB, "alice.pdf"), Format::Epub);
        assert_eq!(detect(ALICE_EPUB, ""), Format::Epub);
        assert_eq!(detect(ALICE_TXT, "alice.epub"), Format::Txt);
    }

    #[test]
    fn an_epub_is_found_by_container_when_the_mimetype_is_missing() {
        let bytes = zip_of(&[
            ("META-INF/container.xml", b"<container/>" as &[u8]),
            ("OEBPS/content.opf", b"<package/>"),
        ]);
        assert_eq!(detect(&bytes, "attachment"), Format::Epub);
    }

    /// The fixed-offset shortcut cannot fire here: `mimetype` is not the first
    /// member, so this exercises reading the member out of the archive.
    #[test]
    fn an_epub_is_found_by_a_late_mimetype_member() {
        let bytes = zip_of(&[
            ("OEBPS/content.opf", b"<package/>" as &[u8]),
            ("mimetype", EPUB_MIME.as_bytes()),
        ]);
        assert_eq!(detect(&bytes, "attachment"), Format::Epub);
    }

    #[test]
    fn a_zipped_fb2_is_fb2() {
        let bytes = zip_of(&[("book.fb2", b"<?xml version=\"1.0\"?><FictionBook/>")]);
        assert_eq!(detect(&bytes, "book.zip"), Format::Fb2);
    }

    #[test]
    fn a_zip_of_two_fb2_files_is_not_a_book() {
        let bytes = zip_of(&[
            ("one.fb2", b"<FictionBook/>" as &[u8]),
            ("two.fb2", b"<FictionBook/>"),
        ]);
        assert_eq!(detect(&bytes, "books.zip"), Format::Unknown);
    }

    #[test]
    fn a_zip_of_images_is_a_comic() {
        let page = b"\x89PNG\r\n\x1a\n" as &[u8];
        let bytes = zip_of(&[("001.png", page), ("002.png", page), ("003.png", page)]);
        assert_eq!(detect(&bytes, "krazy-kat.cbz"), Format::Cbz);
        assert_eq!(detect(&bytes, "attachment"), Format::Cbz);
    }

    /// One stray file among the pages is normal; a comic ships with a
    /// `ComicInfo.xml` more often than not.
    #[test]
    fn a_comic_survives_a_stray_member() {
        let page = b"\xFF\xD8\xFF\xE0" as &[u8];
        let mut members: Vec<(String, &[u8])> = (1..=12)
            .map(|n| (format!("pages/{n:03}.jpg"), page))
            .collect();
        members.push(("ComicInfo.xml".to_string(), b"<ComicInfo/>"));
        members.push(("__MACOSX/._001.jpg".to_string(), b"junk"));
        let borrowed: Vec<(&str, &[u8])> = members.iter().map(|(n, d)| (n.as_str(), *d)).collect();
        assert_eq!(detect(&zip_of(&borrowed), "book.cbz"), Format::Cbz);
    }

    #[test]
    fn a_zip_that_is_mostly_documents_is_not_a_comic() {
        let bytes = zip_of(&[
            ("cover.png", b"\x89PNG\r\n\x1a\n" as &[u8]),
            ("notes.txt", b"hello"),
            ("more.txt", b"hello"),
        ]);
        assert_eq!(detect(&bytes, "archive.zip"), Format::Unknown);
    }

    /// An EPUB is checked for first, so its own images cannot make it a comic.
    #[test]
    fn an_epub_full_of_plates_is_still_an_epub() {
        let bytes = zip_of(&[
            ("META-INF/container.xml", b"<container/>" as &[u8]),
            ("OEBPS/1.png", b"\x89PNG\r\n\x1a\n"),
            ("OEBPS/2.png", b"\x89PNG\r\n\x1a\n"),
        ]);
        assert_eq!(detect(&bytes, "plates.cbz"), Format::Epub);
        assert_eq!(detect(ALICE_EPUB, "alice.cbz"), Format::Epub);
    }

    #[test]
    fn a_damaged_comic_is_still_sent_to_its_parser() {
        let bytes = zip_of(&[("001.png", b"\x89PNG" as &[u8])]);
        assert_eq!(detect(&bytes[..12], "krazy.cbz"), Format::Cbz);
    }

    #[test]
    fn an_unplaceable_zip_is_unknown_unless_named() {
        let bytes = zip_of(&[("notes.txt", b"hello" as &[u8])]);
        assert_eq!(detect(&bytes, "archive.zip"), Format::Unknown);
        assert_eq!(detect(&bytes, "book.epub"), Format::Epub);
    }

    #[test]
    fn a_truncated_zip_does_not_panic() {
        assert_eq!(detect(&ALICE_EPUB[..2000], "x"), Format::Epub);
        let headerless = zip_of(&[("notes.txt", b"hello" as &[u8])]);
        assert_eq!(detect(&headerless[..12], "x"), Format::Unknown);
    }

    #[test]
    fn pdfs_are_found_at_the_front_or_just_behind_it() {
        assert_eq!(detect(b"%PDF-1.7\n1 0 obj\n", "x"), Format::Pdf);
        let mut padded = vec![b'\n'; 40];
        padded.extend_from_slice(b"%PDF-1.4\n");
        assert_eq!(detect(&padded, "x"), Format::Pdf);
        let far = {
            let mut v = vec![b'\n'; 4096];
            v.extend_from_slice(b"%PDF-1.4");
            v
        };
        assert_ne!(detect(&far, "x"), Format::Pdf);
    }

    #[test]
    fn palmdb_types_separate_mobi_from_kf8() {
        assert_eq!(detect(&palm(b"BOOKMOBI", 6, b""), "x"), Format::Mobi);
        assert_eq!(detect(&palm(b"TEXtREAd", 0, b""), "x"), Format::Mobi);
        assert_eq!(detect(&palm(b"BOOKMOBI", 8, b""), "x"), Format::Azw3);
    }

    #[test]
    fn a_dual_format_kindle_file_is_kf8() {
        let mut tail = b"BOUNDARY".to_vec();
        tail.extend_from_slice(&[0u8; 16]);
        tail.extend_from_slice(b"MOBI");
        tail.extend_from_slice(&[0u8; 16]);
        tail.extend_from_slice(&8u32.to_be_bytes());
        assert_eq!(detect(&palm(b"BOOKMOBI", 6, &tail), "x"), Format::Azw3);
    }

    #[test]
    fn the_extension_breaks_the_mobi_tie_only() {
        assert_eq!(
            detect(&palm(b"BOOKMOBI", 6, b""), "book.azw3"),
            Format::Azw3
        );
        assert_eq!(
            detect(&palm(b"BOOKMOBI", 6, b""), "book.mobi"),
            Format::Mobi
        );
        assert_eq!(
            detect(&palm(b"BOOKMOBI", 8, b""), "book.mobi"),
            Format::Azw3
        );
    }

    #[test]
    fn a_short_palm_header_does_not_panic() {
        assert_eq!(detect(b"BOOKMOBI", "x"), Format::Txt);
        let mut stub = vec![0u8; 68];
        stub[60..68].copy_from_slice(b"BOOKMOBI");
        assert_eq!(detect(&stub, "x"), Format::Mobi);
    }

    #[test]
    fn bare_fb2_is_read_through_its_prologue() {
        let fb2 = b"<?xml version=\"1.0\" encoding=\"utf-8\"?>\n<FictionBook xmlns=\"http://www.gribuser.ru/xml/fictionbook/2.0\"><body/></FictionBook>";
        assert_eq!(detect(fb2, "book"), Format::Fb2);
        assert_eq!(detect(fb2, "book.txt"), Format::Fb2);
    }

    #[test]
    fn fb2_in_a_legacy_encoding_is_still_fb2() {
        let mut bytes =
            b"<?xml version=\"1.0\" encoding=\"windows-1251\"?><FictionBook><body><p>".to_vec();
        bytes.extend_from_slice(&[0xCF, 0xF0, 0xE8, 0xE2, 0xE5, 0xF2]);
        bytes.extend_from_slice(b"</p></body></FictionBook>");
        assert_eq!(detect(&bytes, "kniga"), Format::Fb2);
    }

    #[test]
    fn html_is_found_by_doctype_or_root() {
        assert_eq!(
            detect(b"<!DOCTYPE html><html><body>x</body></html>", "p"),
            Format::Html
        );
        assert_eq!(
            detect(b"<html lang=\"en\"><body>x</body></html>", "p"),
            Format::Html
        );
        assert_eq!(detect(b"\n\n  <HTML>\n<body>x", "p"), Format::Html);
        assert_eq!(
            detect(b"<?xml version=\"1.0\"?><!DOCTYPE html><html xmlns=\"http://www.w3.org/1999/xhtml\"><body/></html>", "p"),
            Format::Html
        );
        assert_eq!(
            detect(b"<!-- saved from the web -->\n<html><body>x", "p"),
            Format::Html
        );
    }

    #[test]
    fn markdown_needs_the_extension_to_say_so() {
        let text = b"# Chapter One\n\nIt was a bright cold day in April.\n";
        assert_eq!(detect(text, "notes.md"), Format::Markdown);
        assert_eq!(detect(text, "notes.markdown"), Format::Markdown);
        assert_eq!(detect(text, "notes.txt"), Format::Txt);
        assert_eq!(detect(text, "notes"), Format::Txt);
    }

    #[test]
    fn markdown_quoting_html_is_still_markdown() {
        let text =
            b"Use `<html>` to open a document, like this:\n\n    <html><body></body></html>\n";
        assert_eq!(detect(text, "guide.md"), Format::Markdown);
    }

    #[test]
    fn binary_with_no_signature_is_unknown() {
        assert_eq!(
            detect(&[0u8, 1, 2, 3, 0xFF, 0xFE, 0x00, 0x7F], "x.bin"),
            Format::Unknown
        );
        assert_eq!(
            detect(b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR", "cover.png"),
            Format::Unknown
        );
        assert_eq!(detect(b"", "empty.txt"), Format::Unknown);
    }

    #[test]
    fn cyrillic_plain_text_is_text_in_either_encoding() {
        let utf8 = "Он сказал: «да».\nЭто была долгая зима.\n".repeat(20);
        assert_eq!(detect(utf8.as_bytes(), "kniga.txt"), Format::Txt);
        let (koi8, _, _) = encoding_rs::KOI8_R.encode(&utf8);
        assert_eq!(detect(&koi8, "kniga.txt"), Format::Txt);
        assert!(looks_textual(&koi8));
    }

    #[test]
    fn utf16_text_is_textual() {
        let mut bytes = vec![0xFF, 0xFE];
        for unit in "Chapter one".encode_utf16() {
            bytes.extend_from_slice(&unit.to_le_bytes());
        }
        assert!(looks_textual(&bytes));
    }

    #[test]
    fn textual_rejects_containers_and_accepts_prose() {
        assert!(looks_textual(ALICE_TXT));
        assert!(!looks_textual(ALICE_EPUB));
        assert!(!looks_textual(b""));
        assert!(!looks_textual(b"\x89PNG\r\n\x1a\n\0\0\0\r"));
        assert!(looks_textual(b"plain"));
        assert!(looks_textual("面白い本です。".as_bytes()));
    }

    #[test]
    fn extensions_come_off_urls_and_paths() {
        assert_eq!(extension_of("/books/alice.EPUB"), Some("epub".to_string()));
        assert_eq!(
            extension_of("https://example.org/d/alice.epub?token=1#p"),
            Some("epub".to_string())
        );
        assert_eq!(
            extension_of("C:\\books\\alice.fb2"),
            Some("fb2".to_string())
        );
        assert_eq!(extension_of("download.php"), Some("php".to_string()));
        assert_eq!(extension_of("attachment"), None);
        assert_eq!(extension_of(".hidden"), None);
        assert_eq!(extension_of("book."), None);
        assert_eq!(extension_of("archive.tar.gz"), Some("gz".to_string()));
    }
}
