//! EPUB parsing.
//!
//! OCF zip: locate `META-INF/container.xml`, read the OPF for metadata,
//! manifest and spine, then the NCX or nav document for the table of contents.
//!
//! See the contract in [`super`] — it is binding, not advisory.

use crate::model::ParsedBook;
use crate::{Error, Result};

/// Parse a EPUB file into the normalised model.
///
/// `source_name` is the original filename or the last path segment of the URL;
/// use it only as a fallback title.
pub fn parse(_bytes: &[u8], _source_name: &str) -> Result<ParsedBook> {
    Err(Error::Unsupported("EPUB"))
}
