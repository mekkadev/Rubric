//! The library: one SQLite file holding every book, mark and position.
//!
//! Single-file storage on purpose. A reader's library should be one object they
//! can copy to another machine, back up, or delete — not a directory of opaque
//! caches.

use crate::model::{BookManifest, BookSummary, Highlight, ParsedBook, Progress, SearchHit};
use crate::Result;
use std::path::Path;

/// The schema. Applied on open; `user_version` carries the migration number.
///
/// Chapter text lives in `chapters.html` and is duplicated into an FTS5 index
/// as plain text — the index is content-less (`content=''`) so the prose is
/// stored once and the index holds only postings.
pub const SCHEMA: &str = r#"
PRAGMA journal_mode = WAL;
PRAGMA synchronous  = NORMAL;
PRAGMA foreign_keys = ON;

CREATE TABLE IF NOT EXISTS books (
    id            TEXT PRIMARY KEY,      -- sha256 of the source bytes, 16 hex chars
    title         TEXT NOT NULL,
    authors       TEXT NOT NULL,         -- JSON array
    language      TEXT,
    publisher     TEXT,
    description   TEXT,
    published     TEXT,
    identifier    TEXT,
    format        TEXT NOT NULL,
    source        TEXT NOT NULL,
    toc           TEXT NOT NULL,         -- JSON array of TocEntry
    cover         BLOB,
    cover_mime    TEXT,
    chapter_count INTEGER NOT NULL,
    char_count    INTEGER NOT NULL,
    added_at      INTEGER NOT NULL
);

CREATE TABLE IF NOT EXISTS chapters (
    book_id TEXT NOT NULL REFERENCES books(id) ON DELETE CASCADE,
    idx     INTEGER NOT NULL,
    title   TEXT,
    html    TEXT NOT NULL,
    chars   INTEGER NOT NULL,
    PRIMARY KEY (book_id, idx)
);

CREATE TABLE IF NOT EXISTS resources (
    book_id TEXT NOT NULL REFERENCES books(id) ON DELETE CASCADE,
    name    TEXT NOT NULL,
    mime    TEXT NOT NULL,
    data    BLOB NOT NULL,
    PRIMARY KEY (book_id, name)
);

CREATE TABLE IF NOT EXISTS progress (
    book_id    TEXT PRIMARY KEY REFERENCES books(id) ON DELETE CASCADE,
    chapter    INTEGER NOT NULL,
    offset     INTEGER NOT NULL,
    percent    REAL NOT NULL,
    updated_at INTEGER NOT NULL
);

CREATE TABLE IF NOT EXISTS highlights (
    id         TEXT PRIMARY KEY,
    book_id    TEXT NOT NULL REFERENCES books(id) ON DELETE CASCADE,
    chapter    INTEGER NOT NULL,
    start      INTEGER NOT NULL,
    end        INTEGER NOT NULL,
    text       TEXT NOT NULL,
    note       TEXT,
    created_at INTEGER NOT NULL
);
CREATE INDEX IF NOT EXISTS highlights_by_book ON highlights (book_id, chapter, start);

CREATE TABLE IF NOT EXISTS settings (
    key   TEXT PRIMARY KEY,
    value TEXT NOT NULL
);

CREATE VIRTUAL TABLE IF NOT EXISTS chapter_search
    USING fts5(text, content='', tokenize='unicode61 remove_diacritics 2');

CREATE TABLE IF NOT EXISTS search_map (
    rowid   INTEGER PRIMARY KEY,
    book_id TEXT NOT NULL,
    idx     INTEGER NOT NULL
);
"#;

/// An open library.
pub struct Library {
    #[allow(dead_code)]
    conn: rusqlite::Connection,
}

impl Library {
    /// Open or create the library file, applying [`SCHEMA`].
    pub fn open(_path: &Path) -> Result<Self> {
        unimplemented!("store::Library::open")
    }

    /// An in-memory library, for tests.
    pub fn open_in_memory() -> Result<Self> {
        unimplemented!("store::Library::open_in_memory")
    }

    /// Store a parsed book and return its identifier. Idempotent: storing
    /// content already present returns the existing id and changes nothing,
    /// preserving the reader's progress and marks.
    pub fn insert(&mut self, _book: &ParsedBook, _source: &str) -> Result<String> {
        unimplemented!("store::Library::insert")
    }

    /// Every book, most recently added first, with progress attached.
    pub fn list(&self) -> Result<Vec<BookSummary>> {
        unimplemented!("store::Library::list")
    }

    pub fn summary(&self, _id: &str) -> Result<BookSummary> {
        unimplemented!("store::Library::summary")
    }

    /// Everything needed to open the reading view, without the prose.
    pub fn manifest(&self, _id: &str) -> Result<BookManifest> {
        unimplemented!("store::Library::manifest")
    }

    /// One chapter's HTML with `res:` references resolved to `data:` URIs, so
    /// the reading view can insert it directly.
    pub fn chapter_html(&self, _id: &str, _index: usize) -> Result<String> {
        unimplemented!("store::Library::chapter_html")
    }

    /// Cover image as `(mime, bytes)`.
    pub fn cover(&self, _id: &str) -> Result<Option<(String, Vec<u8>)>> {
        unimplemented!("store::Library::cover")
    }

    pub fn remove(&mut self, _id: &str) -> Result<()> {
        unimplemented!("store::Library::remove")
    }

    pub fn set_progress(&mut self, _id: &str, _progress: Progress) -> Result<()> {
        unimplemented!("store::Library::set_progress")
    }

    pub fn add_highlight(&mut self, _highlight: &Highlight) -> Result<()> {
        unimplemented!("store::Library::add_highlight")
    }

    pub fn highlights(&self, _book_id: &str) -> Result<Vec<Highlight>> {
        unimplemented!("store::Library::highlights")
    }

    pub fn set_note(&mut self, _highlight_id: &str, _note: Option<&str>) -> Result<()> {
        unimplemented!("store::Library::set_note")
    }

    pub fn remove_highlight(&mut self, _highlight_id: &str) -> Result<()> {
        unimplemented!("store::Library::remove_highlight")
    }

    /// Full-text search. `book_id` of `None` searches the whole library.
    /// Excerpts delimit the match with `\u{2}` and `\u{3}`.
    pub fn search(&self, _query: &str, _book_id: Option<&str>) -> Result<Vec<SearchHit>> {
        unimplemented!("store::Library::search")
    }

    pub fn setting(&self, _key: &str) -> Result<Option<String>> {
        unimplemented!("store::Library::setting")
    }

    pub fn set_setting(&mut self, _key: &str, _value: &str) -> Result<()> {
        unimplemented!("store::Library::set_setting")
    }
}
