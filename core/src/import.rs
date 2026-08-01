//! The import pipeline: address or file in, library entry out.

use crate::model::BookSummary;
use crate::store::Library;
use crate::Result;
use std::path::PathBuf;

/// Where a book is coming from.
#[derive(Debug, Clone)]
pub enum Source {
    /// A pasted address. Resolved by [`crate::fetch`].
    Url(String),
    /// A file on disk, from the open panel or a drop onto the window.
    Path(PathBuf),
    /// Bytes already in hand, with a name to detect against.
    Bytes { name: String, data: Vec<u8> },
}

impl Source {
    /// What the library records as the book's origin, shown in the colophon.
    pub fn label(&self) -> String {
        match self {
            Source::Url(url) => url.clone(),
            Source::Path(path) => path
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_else(|| path.to_string_lossy().into_owned()),
            Source::Bytes { name, .. } => name.clone(),
        }
    }
}

/// Fetch or read, detect, parse, and store.
///
/// Rejects a parse that yields no readable text rather than adding an empty
/// book to the library, and returns the existing entry unchanged if the same
/// content is already present — importing the same book twice is a no-op, not
/// a duplicate.
pub fn import(_library: &mut Library, _source: Source) -> Result<BookSummary> {
    Err(crate::Error::Unrecognised)
}

/// Everything up to but not including storage. Split out so it can be tested
/// without a database, and so a future preview-before-adding step has
/// something to call.
pub fn parse_source(_source: &Source) -> Result<crate::ParsedBook> {
    Err(crate::Error::Unrecognised)
}
