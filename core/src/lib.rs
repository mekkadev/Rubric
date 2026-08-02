//! Rubric's reading engine.
//!
//! Deliberately free of any Tauri, window, or platform dependency: this crate
//! is a library that turns bytes into a [`model::ParsedBook`] and keeps a
//! library of them in SQLite. That is what makes it testable on any machine,
//! and what keeps the desktop shell thin.
//!
//! The pipeline runs one direction only:
//!
//! ```text
//! url or path ──> fetch ──> detect ──> formats::* ──> sanitize ──> store
//! ```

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

pub use error::{Error, Result};
pub use model::{
    BookManifest, BookMeta, BookSummary, Chapter, Format, Highlight, ParsedBook, Progress,
    Resource, SearchHit, TocEntry,
};

/// Largest download or file we will open, in bytes. Books above this are
/// almost always scans mislabelled as text.
pub const MAX_BOOK_BYTES: u64 = 512 * 1024 * 1024;

/// Words per minute used for "about N minutes left". Deliberately unhurried.
pub const READING_WPM: f64 = 230.0;

/// Average characters per word, for converting character counts to durations.
pub const CHARS_PER_WORD: f64 = 5.6;

/// Estimated reading time in minutes for a span of text.
pub fn reading_minutes(chars: usize) -> f64 {
    chars as f64 / CHARS_PER_WORD / READING_WPM
}

#[cfg(test)]
mod tests {
    #[test]
    fn reading_time_is_plausible() {
        // A 2,000-word chapter at 230 wpm is roughly nine minutes.
        let minutes = super::reading_minutes(2_000 * 6);
        assert!((8.0..10.0).contains(&minutes), "got {minutes}");
    }
}
