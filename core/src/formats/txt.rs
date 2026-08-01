//! Plain text parsing.
//!
//! Detect the encoding, then infer structure: chapter headings, blank-line
//! paragraph breaks, and the Project Gutenberg header and licence blocks,
//! which should be trimmed.
//!
//! See the contract in [`super`] — it is binding, not advisory.

use crate::model::ParsedBook;
use crate::{Error, Result};

/// Parse a Plain text file into the normalised model.
///
/// `source_name` is the original filename or the last path segment of the URL;
/// use it only as a fallback title.
pub fn parse(_bytes: &[u8], _source_name: &str) -> Result<ParsedBook> {
    Err(Error::Unsupported("Plain text"))
}
