//! One module per input format. Contract every `parse` must honour:
//!
//! * Return HTML already run through [`crate::sanitize`]; nothing downstream
//!   sanitises again.
//! * Reference images as `res:<name>`, matching a [`Resource`] in the result.
//!   Never emit `http://`, `https://`, or `file://` references.
//! * Never invent metadata: an unknown author is an empty vector.
//! * Fall back to `source_name` minus extension for a missing title; a titleless
//!   book cannot be found again in the index.
//! * Prefer a readable result over an error — e.g. a broken table of contents
//!   returns as an empty `toc`.

use crate::model::{Format, ParsedBook};
use crate::Result;

pub mod cbz;
pub mod epub;
pub mod fb2;
pub mod html;
pub mod markdown;
pub mod mobi;
pub mod pdf;
pub mod txt;

pub fn parse(format: Format, bytes: &[u8], source_name: &str) -> Result<ParsedBook> {
    match format {
        Format::Cbz => cbz::parse(bytes, source_name),
        Format::Epub => epub::parse(bytes, source_name),
        Format::Fb2 => fb2::parse(bytes, source_name),
        Format::Mobi | Format::Azw3 => mobi::parse(bytes, source_name),
        Format::Pdf => pdf::parse(bytes, source_name),
        Format::Txt => txt::parse(bytes, source_name),
        Format::Html => html::parse(bytes, source_name),
        Format::Markdown => markdown::parse(bytes, source_name),
        Format::Unknown => Err(crate::Error::Unrecognised),
    }
}

/// Strips the extension and turns `_` and `+` into spaces; never empty.
pub fn title_from_filename(source_name: &str) -> String {
    let stem = source_name
        .rsplit('/')
        .next()
        .unwrap_or(source_name)
        .rsplit_once('.')
        .map(|(stem, _)| stem)
        .unwrap_or(source_name);
    let cleaned = stem.replace(['_', '+'], " ");
    let cleaned = cleaned.trim();
    if cleaned.is_empty() {
        "Untitled".to_string()
    } else {
        cleaned.to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn filename_becomes_a_usable_title() {
        assert_eq!(title_from_filename("war_and_peace.epub"), "war and peace");
        assert_eq!(title_from_filename("/tmp/a/b.fb2"), "b");
        assert_eq!(title_from_filename("noextension"), "noextension");
    }
}
