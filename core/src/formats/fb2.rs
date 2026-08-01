//! FictionBook parsing.
//!
//! A single XML document. Beware encoding: a great many FB2 files in the
//! wild are windows-1251 or koi8-r and declare it only in the XML prologue.
//! `.fb2.zip` and `.fbz` are zipped single documents and arrive here too.
//!
//! See the contract in [`super`] — it is binding, not advisory.

use crate::model::ParsedBook;
use crate::{Error, Result};

/// Parse a FictionBook file into the normalised model.
///
/// `source_name` is the original filename or the last path segment of the URL;
/// use it only as a fallback title.
pub fn parse(_bytes: &[u8], _source_name: &str) -> Result<ParsedBook> {
    Err(Error::Unsupported("FictionBook"))
}
