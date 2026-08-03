//! Rubric's reading engine.
//!
//! ```text
//! url or path ──> fetch ──> detect ──> formats::* ──> sanitize ──> typeset ──> store
//! ```
//!
//! [`typeset`] must remain the last stage to touch a chapter's text before it
//! is stored: every persisted character offset (highlight, reading position,
//! search hit, spoken-word anchor) is counted by [`sanitize::text_of`] over the
//! HTML *as stored*, and typesetting changes that text.

pub mod detect;
pub mod error;
pub mod fetch;
pub mod formats;
pub mod import;
pub mod model;
pub mod narrate;
pub mod opds;
pub mod sanitize;
pub mod store;
pub mod translate;
pub mod typeset;

pub use error::{Error, Result};
pub use model::{
    BookManifest, BookMeta, BookSummary, Chapter, Format, Highlight, ParsedBook, Progress,
    Resource, SearchHit, TocEntry,
};

/// Above this size a file is almost always a scan mislabelled as text.
pub const MAX_BOOK_BYTES: u64 = 512 * 1024 * 1024;

pub const READING_WPM: f64 = 230.0;

pub const CHARS_PER_WORD: f64 = 5.6;

pub fn reading_minutes(chars: usize) -> f64 {
    chars as f64 / CHARS_PER_WORD / READING_WPM
}

#[cfg(test)]
mod tests {
    #[test]
    fn reading_time_is_plausible() {
        // 2,000 words at 230 wpm is roughly nine minutes.
        let minutes = super::reading_minutes(2_000 * 6);
        assert!((8.0..10.0).contains(&minutes), "got {minutes}");
    }
}
