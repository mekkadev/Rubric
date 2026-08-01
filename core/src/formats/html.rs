//! HTML parsing.
//!
//! A single saved web page or a chapter file. Strip navigation, scripts and
//! styling down to the article body.
//!
//! See the contract in [`super`] — it is binding, not advisory.

use crate::model::ParsedBook;
use crate::{Error, Result};

/// Parse a HTML file into the normalised model.
///
/// `source_name` is the original filename or the last path segment of the URL;
/// use it only as a fallback title.
pub fn parse(_bytes: &[u8], _source_name: &str) -> Result<ParsedBook> {
    Err(Error::Unsupported("HTML"))
}
