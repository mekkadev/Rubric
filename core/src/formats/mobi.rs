//! Mobipocket parsing.
//!
//! PalmDB container. MOBI 6 is PalmDOC LZ77 over HTML; KF8/AZW3 carries a
//! second, EPUB-like section. DRM-protected files must fail with `Error::Drm`,
//! never with a parse error.
//!
//! See the contract in [`super`] — it is binding, not advisory.

use crate::model::ParsedBook;
use crate::{Error, Result};

/// Parse a Mobipocket file into the normalised model.
///
/// `source_name` is the original filename or the last path segment of the URL;
/// use it only as a fallback title.
pub fn parse(_bytes: &[u8], _source_name: &str) -> Result<ParsedBook> {
    Err(Error::Unsupported("Mobipocket"))
}
