//! Format detection.
//!
//! Content first, filename last. Books arrive from the web with wrong or
//! missing extensions constantly — `?download=1`, `book.php`, `attachment` —
//! so the magic bytes are the truth and the name is only a hint.

use crate::model::Format;

/// Identify a book by its bytes, using `name_hint` (a filename or URL segment)
/// only to break ties.
///
/// Signals to use, in order:
///
/// * `PK\x03\x04` plus a `mimetype` member reading `application/epub+zip`, or a
///   `META-INF/container.xml` member → [`Format::Epub`]
/// * a zip containing exactly one `.fb2` → [`Format::Fb2`]
/// * `%PDF-` → [`Format::Pdf`]
/// * `BOOKMOBI` or `TEXtREAd` at offset 60 → [`Format::Mobi`]; the KF8 marker
///   → [`Format::Azw3`]
/// * an XML prologue with a `<FictionBook` root → [`Format::Fb2`]
/// * `<!DOCTYPE html` or `<html` early in the text → [`Format::Html`]
/// * otherwise, if the bytes decode as text, [`Format::Markdown`] when the
///   extension says so, else [`Format::Txt`]
/// * binary with no match → [`Format::Unknown`]
pub fn detect(_bytes: &[u8], _name_hint: &str) -> Format {
    Format::Unknown
}

/// Whether a byte slice looks like text rather than a binary container. Used by
/// detection and by the import pipeline's "this is a web page, not a book"
/// check.
pub fn looks_textual(_bytes: &[u8]) -> bool {
    false
}
