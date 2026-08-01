//! PDF parsing.
//!
//! Text extraction only — Rubric reflows prose, it does not render fixed
//! pages. Scanned PDFs with no text layer must fail clearly rather than
//! producing an empty book.
//!
//! See the contract in [`super`] — it is binding, not advisory.

use crate::model::ParsedBook;
use crate::{Error, Result};

/// Parse a PDF file into the normalised model.
///
/// `source_name` is the original filename or the last path segment of the URL;
/// use it only as a fallback title.
pub fn parse(_bytes: &[u8], _source_name: &str) -> Result<ParsedBook> {
    Err(Error::Unsupported("PDF"))
}
