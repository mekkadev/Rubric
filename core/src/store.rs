//! The library: one SQLite file holding every book, mark and position.
//!
//! Single-file storage on purpose. A reader's library should be one object they
//! can copy to another machine, back up, or delete — not a directory of opaque
//! caches.

use crate::model::{
    BookManifest, BookMeta, BookSummary, Bookmark, Format, Highlight, LogDay, LogSummary,
    MarkerInk, ParsedBook, Progress, SearchHit, TocEntry,
};
use crate::narrate::studio::{NarrationState, NarrationStatus, Timing};
use crate::narrate::voice::Pcm;
use crate::sanitize::{rewrite_refs, text_of};
use crate::{Error, Result};
use base64::Engine;
use rusqlite::{params, Connection, OptionalExtension, Row};
use sha2::{Digest, Sha256};
use std::cell::RefCell;
use std::collections::HashMap;
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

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
    ink        TEXT NOT NULL DEFAULT 'rubric',
    created_at INTEGER NOT NULL
);
CREATE INDEX IF NOT EXISTS highlights_by_book ON highlights (book_id, chapter, start);

CREATE TABLE IF NOT EXISTS bookmarks (
    id         TEXT PRIMARY KEY,
    book_id    TEXT NOT NULL REFERENCES books(id) ON DELETE CASCADE,
    chapter    INTEGER NOT NULL,
    offset     INTEGER NOT NULL,
    label      TEXT NOT NULL,
    created_at INTEGER NOT NULL
);
CREATE INDEX IF NOT EXISTS bookmarks_by_book ON bookmarks (book_id, chapter, "offset");

-- The original file, kept only for the formats the interface shows rather than
-- reflows. Storing an EPUB here would double the library for nothing: its
-- chapters are already in `chapters`.
CREATE TABLE IF NOT EXISTS documents (
    book_id TEXT PRIMARY KEY REFERENCES books(id) ON DELETE CASCADE,
    mime    TEXT NOT NULL,
    data    BLOB NOT NULL
);

CREATE TABLE IF NOT EXISTS reading_log (
    day     INTEGER NOT NULL,      -- Unix day, UTC: seconds / 86400
    book_id TEXT NOT NULL REFERENCES books(id) ON DELETE CASCADE,
    seconds INTEGER NOT NULL,
    PRIMARY KEY (day, book_id)
);

CREATE TABLE IF NOT EXISTS settings (
    key   TEXT PRIMARY KEY,
    value TEXT NOT NULL
);

-- One chapter read aloud. `samples` is signed 16-bit mono, little-endian, at
-- `rate` — the one audio format that crosses any boundary in this crate. Kept
-- inside the library file rather than beside it, so a reader's audiobook copies
-- to another machine with their books and is deleted with them.
CREATE TABLE IF NOT EXISTS narration (
    book_id     TEXT NOT NULL REFERENCES books(id) ON DELETE CASCADE,
    chapter     INTEGER NOT NULL,
    voice       TEXT NOT NULL,
    samples     BLOB NOT NULL,
    rate        INTEGER NOT NULL,
    seconds     REAL NOT NULL,
    rendered_at INTEGER NOT NULL,
    PRIMARY KEY (book_id, chapter)
);

-- Where every spoken span sits, in both coordinates at once: "start" and "end"
-- are characters into the chapter's visible text, `at` and `seconds` are into
-- its audio. This table is what lets the page follow the voice and the voice
-- resume from where the eye stopped.
CREATE TABLE IF NOT EXISTS narration_timing (
    book_id TEXT NOT NULL REFERENCES books(id) ON DELETE CASCADE,
    chapter INTEGER NOT NULL,
    idx     INTEGER NOT NULL,
    "start" INTEGER NOT NULL,
    "end"   INTEGER NOT NULL,
    at      REAL NOT NULL,
    seconds REAL NOT NULL,
    PRIMARY KEY (book_id, chapter, idx)
);

CREATE TABLE IF NOT EXISTS narration_state (
    book_id TEXT PRIMARY KEY REFERENCES books(id) ON DELETE CASCADE,
    state   TEXT NOT NULL,
    voice   TEXT,
    done    INTEGER NOT NULL,
    total   INTEGER NOT NULL,
    seconds REAL NOT NULL,
    message TEXT
);

-- Keys for services the reader signed up to. Kept apart from `settings`
-- because settings are handed to the interface whole and these never are: they
-- are written by name, read by name, and no method in this file lists them.
CREATE TABLE IF NOT EXISTS secrets (
    name  TEXT PRIMARY KEY,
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

/// `search_map` is reached by book on every search that is scoped to one book,
/// and on every removal; without this the planner scans it whole.
const INDEXES: &str = "
CREATE INDEX IF NOT EXISTS search_map_by_book ON search_map (book_id, idx);
";

/// A scratch index used only to cut excerpts. See [`Library::search`].
const EXCERPT_TABLE: &str = "
CREATE VIRTUAL TABLE IF NOT EXISTS temp.search_excerpts
    USING fts5(text, tokenize='unicode61 remove_diacritics 2');
";

/// Columns [`SCHEMA`] gained after libraries had already been written with it.
/// `CREATE TABLE IF NOT EXISTS` cannot widen a table that exists, so each of
/// these is looked for by name and added if it is missing. The default in the
/// statement is what an existing row means: a mark made before there was a
/// choice of ink was made in rubric, and it keeps that colour.
const ADDED_COLUMNS: [(&str, &str, &str); 1] = [(
    "highlights",
    "ink",
    "ALTER TABLE highlights ADD COLUMN ink TEXT NOT NULL DEFAULT 'rubric'",
)];

/// Bumped when [`SCHEMA`] gains something. Every statement in it is
/// `IF NOT EXISTS`, so a library file written by an earlier version opens,
/// gains the new tables, and keeps everything it already held; anything that
/// cannot be expressed that way is in [`ADDED_COLUMNS`].
const SCHEMA_VERSION: i32 = 4;

/// Progress at or past which a book counts as finished in the reading log.
/// Books end in acknowledgements and indexes that nobody reads to the last
/// character, so the last few percent are not withheld from the reader.
const FINISHED_PERCENT: f64 = 0.97;

/// Seconds in a day. Days in the log are Unix days in UTC — the reader's
/// timezone is a display decision, not a storage one.
const DAY_SECONDS: i64 = 86_400;

/// More hits than this is not a result the reader can use; it is a word that
/// wanted a different tool.
const MAX_HITS: usize = 200;

/// Tokens of context around a match in an excerpt.
const EXCERPT_TOKENS: i64 = 14;

const BASE64: base64::engine::GeneralPurpose = base64::engine::general_purpose::STANDARD;

const SUMMARY_SELECT: &str = "SELECT b.id, b.title, b.authors, b.format, b.language, \
     b.chapter_count, b.char_count, b.added_at, b.source, b.cover IS NOT NULL, \
     p.chapter, p.\"offset\", p.percent, p.updated_at \
     FROM books b LEFT JOIN progress p ON p.book_id = b.id";

/// A search result as it comes off the FTS query, before its excerpt is cut:
/// search rowid, book id, book title, chapter index, chapter title, chapter
/// text.
type Hit = (i64, String, String, usize, Option<String>, String);

/// An open library.
pub struct Library {
    conn: rusqlite::Connection,
}

/// What is known about a rendered chapter without its samples: the row in
/// `narration` with the audio left out.
#[derive(Debug, Clone, PartialEq)]
pub struct Rendered {
    /// The voice that read it, so a book asked for in another voice is known to
    /// need rendering again.
    pub voice: String,
    pub rate: u32,
    pub seconds: f64,
    pub rendered_at: i64,
}

impl Library {
    /// Open or create the library file, applying [`SCHEMA`].
    pub fn open(path: &Path) -> Result<Self> {
        Self::prepare(Connection::open(path)?)
    }

    /// An in-memory library, for tests.
    pub fn open_in_memory() -> Result<Self> {
        Self::prepare(Connection::open_in_memory()?)
    }

    fn prepare(conn: Connection) -> Result<Self> {
        conn.execute_batch(SCHEMA)?;
        conn.execute_batch(INDEXES)?;
        widen(&conn)?;
        conn.pragma_update(None, "user_version", SCHEMA_VERSION)?;
        Ok(Library { conn })
    }

    /// Store a parsed book and return its identifier. Idempotent: storing
    /// content already present returns the existing id and changes nothing,
    /// preserving the reader's progress and marks.
    ///
    /// `bytes` are the file the book was parsed from. For the formats the
    /// interface shows rather than reflows they are kept whole, and read back
    /// by [`Library::document`]; for everything else they only identify the
    /// book. Pass an empty slice if the source file is not to hand.
    pub fn insert(&mut self, book: &ParsedBook, source: &str, bytes: &[u8]) -> Result<String> {
        let texts: Vec<String> = book.chapters.iter().map(|c| text_of(&c.html)).collect();
        let id = content_id(&book.meta.title, &book.meta.authors, &texts, bytes);
        if self.exists(&id)? {
            return Ok(id);
        }

        let lengths: Vec<i64> = texts.iter().map(|t| t.chars().count() as i64).collect();
        let tx = self.conn.transaction()?;
        {
            tx.prepare_cached(
                "INSERT INTO books (id, title, authors, language, publisher, description, \
                 published, identifier, format, source, toc, cover, cover_mime, chapter_count, \
                 char_count, added_at) \
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16)",
            )?
            .execute(params![
                id,
                book.meta.title,
                json_or(&book.meta.authors, "[]"),
                book.meta.language,
                book.meta.publisher,
                book.meta.description,
                book.meta.published,
                book.meta.identifier,
                format_name(book.format),
                source,
                json_or(&book.toc, "[]"),
                book.cover.as_ref().map(|c| &c.data),
                book.cover.as_ref().map(|c| &c.mime),
                book.chapters.len() as i64,
                lengths.iter().sum::<i64>(),
                now_secs(),
            ])?;

            let mut chapter_stmt = tx.prepare_cached(
                "INSERT INTO chapters (book_id, idx, title, html, chars) VALUES (?1, ?2, ?3, ?4, ?5)",
            )?;
            let mut map_stmt =
                tx.prepare_cached("INSERT INTO search_map (book_id, idx) VALUES (?1, ?2)")?;
            let mut fts_stmt =
                tx.prepare_cached("INSERT INTO chapter_search (rowid, text) VALUES (?1, ?2)")?;
            for (index, chapter) in book.chapters.iter().enumerate() {
                let at = index as i64;
                chapter_stmt.execute(params![
                    id,
                    at,
                    chapter.title,
                    chapter.html,
                    lengths[index]
                ])?;
                map_stmt.execute(params![id, at])?;
                let rowid = tx.last_insert_rowid();
                fts_stmt.execute(params![rowid, texts[index]])?;
            }

            // A book may name the same asset twice; the first one wins rather
            // than the whole import failing on a duplicate key.
            let mut resource_stmt = tx.prepare_cached(
                "INSERT OR IGNORE INTO resources (book_id, name, mime, data) VALUES (?1, ?2, ?3, ?4)",
            )?;
            for resource in &book.resources {
                resource_stmt.execute(params![id, resource.name, resource.mime, resource.data])?;
            }

            if let Some(mime) = book.format.document_mime() {
                if !bytes.is_empty() {
                    tx.prepare_cached(
                        "INSERT INTO documents (book_id, mime, data) VALUES (?1, ?2, ?3)",
                    )?
                    .execute(params![id, mime, bytes])?;
                }
            }
        }
        tx.commit()?;
        Ok(id)
    }

    /// The original file, for a book the interface shows rather than reflows.
    /// `None` when none was kept, which is every format but PDF and CBZ, and
    /// also any identifier the library does not hold.
    pub fn document(&self, id: &str) -> Result<Option<(String, Vec<u8>)>> {
        Ok(self
            .conn
            .prepare_cached("SELECT mime, data FROM documents WHERE book_id = ?1")?
            .query_row(params![id], |row| {
                Ok((row.get::<_, String>(0)?, row.get::<_, Vec<u8>>(1)?))
            })
            .optional()?)
    }

    /// Every book, most recently added first, with progress attached.
    pub fn list(&self) -> Result<Vec<BookSummary>> {
        let sql = format!("{SUMMARY_SELECT} ORDER BY b.added_at DESC, b.rowid DESC");
        let mut stmt = self.conn.prepare_cached(&sql)?;
        let rows = stmt.query_map([], summary_from_row)?;
        Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
    }

    pub fn summary(&self, id: &str) -> Result<BookSummary> {
        let sql = format!("{SUMMARY_SELECT} WHERE b.id = ?1");
        self.conn
            .prepare_cached(&sql)?
            .query_row(params![id], summary_from_row)
            .optional()?
            .ok_or(Error::NoSuchBook)
    }

    /// Everything needed to open the reading view, without the prose.
    pub fn manifest(&self, id: &str) -> Result<BookManifest> {
        let (meta, format, toc) = self
            .conn
            .prepare_cached(
                "SELECT title, authors, language, publisher, description, published, identifier, \
                 format, toc FROM books WHERE id = ?1",
            )?
            .query_row(params![id], |row| {
                let meta = BookMeta {
                    title: row.get(0)?,
                    authors: json_from(&row.get::<_, String>(1)?),
                    language: row.get(2)?,
                    publisher: row.get(3)?,
                    description: row.get(4)?,
                    published: row.get(5)?,
                    identifier: row.get(6)?,
                };
                let format = format_from_name(&row.get::<_, String>(7)?);
                let toc: Vec<TocEntry> = json_from(&row.get::<_, String>(8)?);
                Ok((meta, format, toc))
            })
            .optional()?
            .ok_or(Error::NoSuchBook)?;

        let mut stmt = self
            .conn
            .prepare_cached("SELECT title, chars FROM chapters WHERE book_id = ?1 ORDER BY idx")?;
        let rows = stmt.query_map(params![id], |row| {
            Ok((row.get::<_, Option<String>>(0)?, count(row.get(1)?)))
        })?;
        let mut chapter_titles = Vec::new();
        let mut chapter_lengths = Vec::new();
        for row in rows {
            let (title, chars) = row?;
            chapter_titles.push(title);
            chapter_lengths.push(chars);
        }

        Ok(BookManifest {
            id: id.to_string(),
            meta,
            format,
            toc,
            chapter_lengths,
            chapter_titles,
            progress: self.progress(id)?,
        })
    }

    /// One chapter's HTML with `res:` references resolved to `data:` URIs, so
    /// the reading view can insert it directly.
    ///
    /// A `res:` reference that names no resource is left alone: parsers use the
    /// same form for chapter-to-chapter links, which the reading view resolves
    /// itself.
    pub fn chapter_html(&self, id: &str, index: usize) -> Result<String> {
        let html: String = self
            .conn
            .prepare_cached("SELECT html FROM chapters WHERE book_id = ?1 AND idx = ?2")?
            .query_row(params![id, index as i64], |row| row.get(0))
            .optional()?
            .ok_or(Error::NoSuchBook)?;

        if !html.contains("res:") {
            return Ok(html);
        }

        let seen: RefCell<HashMap<String, Option<String>>> = RefCell::new(HashMap::new());
        Ok(rewrite_refs(&html, &|reference| {
            let Some(name) = reference.strip_prefix("res:") else {
                return Some(reference.to_string());
            };
            let cached = seen.borrow().get(name).cloned();
            let resolved = match cached {
                Some(hit) => hit,
                None => {
                    let hit = self.resource_uri(id, name).unwrap_or(None);
                    seen.borrow_mut().insert(name.to_string(), hit.clone());
                    hit
                }
            };
            Some(resolved.unwrap_or_else(|| reference.to_string()))
        }))
    }

    /// One chapter's HTML exactly as it was stored, with its `res:` references
    /// left alone.
    ///
    /// [`Library::chapter_html`] is for the reading page and inlines every
    /// image the chapter names, which for a plate-heavy book is megabytes of
    /// base64. Narration reads the words and never looks at the pictures, so it
    /// asks for this instead.
    pub fn chapter_source(&self, id: &str, index: usize) -> Result<String> {
        self.conn
            .prepare_cached("SELECT html FROM chapters WHERE book_id = ?1 AND idx = ?2")?
            .query_row(params![id, index as i64], |row| row.get(0))
            .optional()?
            .ok_or(Error::NoSuchBook)
    }

    /// Cover image as `(mime, bytes)`.
    pub fn cover(&self, id: &str) -> Result<Option<(String, Vec<u8>)>> {
        let row = self
            .conn
            .prepare_cached("SELECT cover_mime, cover FROM books WHERE id = ?1")?
            .query_row(params![id], |row| {
                Ok((
                    row.get::<_, Option<String>>(0)?,
                    row.get::<_, Option<Vec<u8>>>(1)?,
                ))
            })
            .optional()?
            .ok_or(Error::NoSuchBook)?;
        Ok(match row {
            (Some(mime), Some(data)) => Some((mime, data)),
            _ => None,
        })
    }

    pub fn remove(&mut self, id: &str) -> Result<()> {
        if !self.exists(id)? {
            return Err(Error::NoSuchBook);
        }
        let tx = self.conn.transaction()?;
        {
            // A content-less FTS index cannot delete a row on its own: it has to
            // be handed back the text it was given.
            let mut stmt = tx.prepare_cached(
                "SELECT m.rowid, c.html FROM search_map m \
                 JOIN chapters c ON c.book_id = m.book_id AND c.idx = m.idx \
                 WHERE m.book_id = ?1",
            )?;
            let indexed = stmt
                .query_map(params![id], |row| {
                    Ok((row.get::<_, i64>(0)?, row.get::<_, String>(1)?))
                })?
                .collect::<rusqlite::Result<Vec<_>>>()?;
            let mut unindex = tx.prepare_cached(
                "INSERT INTO chapter_search (chapter_search, rowid, text) VALUES ('delete', ?1, ?2)",
            )?;
            for (rowid, html) in indexed {
                unindex.execute(params![rowid, text_of(&html)])?;
            }
            tx.prepare_cached("DELETE FROM search_map WHERE book_id = ?1")?
                .execute(params![id])?;
            tx.prepare_cached("DELETE FROM books WHERE id = ?1")?
                .execute(params![id])?;
        }
        tx.commit()?;
        Ok(())
    }

    pub fn set_progress(&mut self, id: &str, progress: Progress) -> Result<()> {
        if !self.exists(id)? {
            return Err(Error::NoSuchBook);
        }
        self.conn
            .prepare_cached(
                "INSERT INTO progress (book_id, chapter, \"offset\", percent, updated_at) \
                 VALUES (?1, ?2, ?3, ?4, ?5) \
                 ON CONFLICT(book_id) DO UPDATE SET chapter = excluded.chapter, \
                 \"offset\" = excluded.\"offset\", percent = excluded.percent, \
                 updated_at = excluded.updated_at",
            )?
            .execute(params![
                id,
                progress.chapter as i64,
                progress.offset as i64,
                progress.percent,
                progress.updated_at
            ])?;
        Ok(())
    }

    pub fn add_highlight(&mut self, highlight: &Highlight) -> Result<()> {
        if !self.exists(&highlight.book_id)? {
            return Err(Error::NoSuchBook);
        }
        self.conn
            .prepare_cached(
                "INSERT INTO highlights (id, book_id, chapter, \"start\", \"end\", text, note, \
                 ink, created_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9) \
                 ON CONFLICT(id) DO UPDATE SET chapter = excluded.chapter, \
                 \"start\" = excluded.\"start\", \"end\" = excluded.\"end\", \
                 text = excluded.text, note = excluded.note, ink = excluded.ink",
            )?
            .execute(params![
                highlight.id,
                highlight.book_id,
                highlight.chapter as i64,
                highlight.start as i64,
                highlight.end as i64,
                highlight.text,
                highlight.note,
                ink_name(highlight.ink),
                highlight.created_at
            ])?;
        Ok(())
    }

    pub fn highlights(&self, book_id: &str) -> Result<Vec<Highlight>> {
        let mut stmt = self.conn.prepare_cached(
            "SELECT id, book_id, chapter, \"start\", \"end\", text, note, ink, created_at \
             FROM highlights WHERE book_id = ?1 ORDER BY chapter, \"start\", \"end\"",
        )?;
        let rows = stmt.query_map(params![book_id], |row| {
            Ok(Highlight {
                id: row.get(0)?,
                book_id: row.get(1)?,
                chapter: count(row.get(2)?),
                start: count(row.get(3)?),
                end: count(row.get(4)?),
                text: row.get(5)?,
                note: row.get(6)?,
                ink: ink_from_row(row.get(7)?),
                created_at: row.get(8)?,
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
    }

    /// Change the ink an existing mark is made in. The mark itself does not
    /// move: a reader recolouring a passage is sorting it, not re-marking it.
    pub fn set_ink(&mut self, highlight_id: &str, ink: MarkerInk) -> Result<()> {
        let changed = self
            .conn
            .prepare_cached("UPDATE highlights SET ink = ?2 WHERE id = ?1")?
            .execute(params![highlight_id, ink_name(ink)])?;
        if changed == 0 {
            return Err(Error::NoSuchBook);
        }
        Ok(())
    }

    pub fn set_note(&mut self, highlight_id: &str, note: Option<&str>) -> Result<()> {
        let changed = self
            .conn
            .prepare_cached("UPDATE highlights SET note = ?2 WHERE id = ?1")?
            .execute(params![highlight_id, note])?;
        if changed == 0 {
            return Err(Error::NoSuchBook);
        }
        Ok(())
    }

    pub fn remove_highlight(&mut self, highlight_id: &str) -> Result<()> {
        self.conn
            .prepare_cached("DELETE FROM highlights WHERE id = ?1")?
            .execute(params![highlight_id])?;
        Ok(())
    }

    pub fn add_bookmark(&mut self, bookmark: &Bookmark) -> Result<()> {
        if !self.exists(&bookmark.book_id)? {
            return Err(Error::NoSuchBook);
        }
        self.conn
            .prepare_cached(
                "INSERT INTO bookmarks (id, book_id, chapter, \"offset\", label, created_at) \
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6) \
                 ON CONFLICT(id) DO UPDATE SET chapter = excluded.chapter, \
                 \"offset\" = excluded.\"offset\", label = excluded.label",
            )?
            .execute(params![
                bookmark.id,
                bookmark.book_id,
                bookmark.chapter as i64,
                bookmark.offset as i64,
                bookmark.label,
                bookmark.created_at
            ])?;
        Ok(())
    }

    /// A book's bookmarks in reading order, which is the order the reader will
    /// meet them again.
    pub fn bookmarks(&self, book_id: &str) -> Result<Vec<Bookmark>> {
        let mut stmt = self.conn.prepare_cached(
            "SELECT id, book_id, chapter, \"offset\", label, created_at \
             FROM bookmarks WHERE book_id = ?1 ORDER BY chapter, \"offset\"",
        )?;
        let rows = stmt.query_map(params![book_id], |row| {
            Ok(Bookmark {
                id: row.get(0)?,
                book_id: row.get(1)?,
                chapter: count(row.get(2)?),
                offset: count(row.get(3)?),
                label: row.get(4)?,
                created_at: row.get(5)?,
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
    }

    pub fn remove_bookmark(&mut self, bookmark_id: &str) -> Result<()> {
        self.conn
            .prepare_cached("DELETE FROM bookmarks WHERE id = ?1")?
            .execute(params![bookmark_id])?;
        Ok(())
    }

    /// Add time to today's total for a book. Called on a timer while a book is
    /// open, so it accumulates rather than replaces.
    pub fn log_reading(&mut self, book_id: &str, seconds: i64) -> Result<()> {
        self.log_reading_on(now_secs() / DAY_SECONDS, book_id, seconds)
    }

    /// The same, for an explicit day. Private because the only day a reader can
    /// be reading on is today; the tests need the others.
    fn log_reading_on(&mut self, day: i64, book_id: &str, seconds: i64) -> Result<()> {
        if !self.exists(book_id)? {
            return Err(Error::NoSuchBook);
        }
        if seconds <= 0 {
            return Ok(());
        }
        self.conn
            .prepare_cached(
                "INSERT INTO reading_log (day, book_id, seconds) VALUES (?1, ?2, ?3) \
                 ON CONFLICT(day, book_id) DO UPDATE \
                 SET seconds = reading_log.seconds + excluded.seconds",
            )?
            .execute(params![day, book_id, seconds])?;
        Ok(())
    }

    /// What the reading log adds up to. Days with no reading are absent rather
    /// than zero, so the interface decides how to draw a gap.
    pub fn reading_log(&self) -> Result<LogSummary> {
        let mut stmt = self.conn.prepare_cached(
            "SELECT day, sum(seconds) FROM reading_log GROUP BY day ORDER BY day",
        )?;
        let days = stmt
            .query_map([], |row| {
                Ok(LogDay {
                    day: row.get(0)?,
                    minutes: minutes_of(row.get(1)?),
                })
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;

        // Started and finished are read from progress, not from the log: a book
        // is started because it was read into, not because a timer fired.
        let started = self.count_of("SELECT count(*) FROM progress WHERE percent > 0.0")?;
        let finished = self.count_of(&format!(
            "SELECT count(*) FROM progress WHERE percent >= {FINISHED_PERCENT}"
        ))?;

        Ok(LogSummary {
            total_minutes: days.iter().map(|d| d.minutes).sum(),
            streak: longest_streak(&days),
            books_started: started,
            books_finished: finished,
            days,
        })
    }

    fn count_of(&self, sql: &str) -> Result<usize> {
        Ok(count(
            self.conn
                .prepare_cached(sql)?
                .query_row([], |row| row.get(0))?,
        ))
    }

    /// Full-text search. `book_id` of `None` searches the whole library.
    /// Excerpts delimit the match with `\u{2}` and `\u{3}`.
    ///
    /// The query is read as one phrase — a reader searching a book is looking
    /// for a passage, not for documents containing some words — and is reduced
    /// to alphanumeric runs first, so nothing the reader types can be FTS5
    /// syntax.
    pub fn search(&self, query: &str, book_id: Option<&str>) -> Result<Vec<SearchHit>> {
        let Some(phrase) = fts_phrase(query) else {
            return Ok(Vec::new());
        };

        let mut stmt = self.conn.prepare_cached(
            "SELECT m.rowid, m.book_id, b.title, m.idx, c.title, c.html \
             FROM chapter_search \
             JOIN search_map m ON m.rowid = chapter_search.rowid \
             JOIN books b ON b.id = m.book_id \
             JOIN chapters c ON c.book_id = m.book_id AND c.idx = m.idx \
             WHERE chapter_search MATCH ?1 AND (?2 IS NULL OR m.book_id = ?2) \
             ORDER BY rank LIMIT ?3",
        )?;
        let hits = stmt
            .query_map(params![phrase, book_id, MAX_HITS as i64], |row| {
                Ok((
                    row.get::<_, i64>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, String>(2)?,
                    count(row.get(3)?),
                    row.get::<_, Option<String>>(4)?,
                    text_of(&row.get::<_, String>(5)?),
                ))
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        if hits.is_empty() {
            return Ok(Vec::new());
        }

        let excerpts = self.excerpts(&phrase, &hits)?;
        Ok(hits
            .into_iter()
            .map(
                |(rowid, book_id, book_title, chapter, chapter_title, text)| SearchHit {
                    book_id,
                    book_title,
                    chapter,
                    chapter_title,
                    excerpt: excerpts
                        .get(&rowid)
                        .cloned()
                        .unwrap_or_else(|| head_of(&text)),
                },
            )
            .collect())
    }

    /// Cut one excerpt per hit with `snippet()`.
    ///
    /// The stored index holds no text, so `snippet()` over it returns nothing;
    /// the matched chapters are re-indexed into a scratch table that does hold
    /// text, with the same tokenizer, and snipped there.
    fn excerpts(&self, phrase: &str, hits: &[Hit]) -> Result<HashMap<i64, String>> {
        self.conn.execute_batch(EXCERPT_TABLE)?;
        self.conn.execute("DELETE FROM search_excerpts", [])?;
        {
            let mut stmt = self
                .conn
                .prepare_cached("INSERT INTO search_excerpts (rowid, text) VALUES (?1, ?2)")?;
            for (rowid, _, _, _, _, text) in hits {
                stmt.execute(params![rowid, text])?;
            }
        }
        let mut stmt = self.conn.prepare_cached(
            "SELECT rowid, snippet(search_excerpts, 0, char(2), char(3), '…', ?2) \
             FROM search_excerpts WHERE search_excerpts MATCH ?1",
        )?;
        let rows = stmt.query_map(params![phrase, EXCERPT_TOKENS], |row| {
            Ok((row.get::<_, i64>(0)?, row.get::<_, String>(1)?))
        })?;
        Ok(rows.collect::<rusqlite::Result<HashMap<_, _>>>()?)
    }

    pub fn setting(&self, key: &str) -> Result<Option<String>> {
        Ok(self
            .conn
            .prepare_cached("SELECT value FROM settings WHERE key = ?1")?
            .query_row(params![key], |row| row.get(0))
            .optional()?)
    }

    pub fn set_setting(&mut self, key: &str, value: &str) -> Result<()> {
        self.conn
            .prepare_cached(
                "INSERT INTO settings (key, value) VALUES (?1, ?2) \
                 ON CONFLICT(key) DO UPDATE SET value = excluded.value",
            )?
            .execute(params![key, value])?;
        Ok(())
    }

    /* ---- Narration ------------------------------------------------------ */

    /// What is known about a rendered chapter without reading its audio back:
    /// which voice made it, at what rate, how long it is. Every question the
    /// studio asks before deciding whether to render a chapter again is
    /// answered from here, so a resumed book does not pull megabytes of samples
    /// off disk to look at them.
    pub fn narration(&self, book_id: &str, chapter: usize) -> Result<Option<Rendered>> {
        Ok(self
            .conn
            .prepare_cached(
                "SELECT voice, rate, seconds, rendered_at FROM narration \
                 WHERE book_id = ?1 AND chapter = ?2",
            )?
            .query_row(params![book_id, chapter as i64], |row| {
                Ok(Rendered {
                    voice: row.get(0)?,
                    rate: rate_of(row.get(1)?),
                    seconds: row.get(2)?,
                    rendered_at: row.get(3)?,
                })
            })
            .optional()?)
    }

    /// One chapter's audio, or `None` when this chapter has not been rendered.
    /// What `audioUrl` is served from.
    pub fn audio(&self, book_id: &str, chapter: usize) -> Result<Option<Pcm>> {
        Ok(self
            .conn
            .prepare_cached(
                "SELECT samples, rate FROM narration WHERE book_id = ?1 AND chapter = ?2",
            )?
            .query_row(params![book_id, chapter as i64], |row| {
                Ok(Pcm {
                    samples: samples_from_blob(&row.get::<_, Vec<u8>>(0)?),
                    rate: rate_of(row.get(1)?),
                })
            })
            .optional()?)
    }

    /// Keep a chapter's audio, replacing whatever was there. Replacing rather
    /// than refusing: a chapter re-read in another voice is the same chapter.
    pub fn set_audio(
        &mut self,
        book_id: &str,
        chapter: usize,
        voice: &str,
        audio: &Pcm,
    ) -> Result<()> {
        if !self.exists(book_id)? {
            return Err(Error::NoSuchBook);
        }
        self.conn
            .prepare_cached(
                "INSERT INTO narration (book_id, chapter, voice, samples, rate, seconds, \
                 rendered_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7) \
                 ON CONFLICT(book_id, chapter) DO UPDATE SET voice = excluded.voice, \
                 samples = excluded.samples, rate = excluded.rate, seconds = excluded.seconds, \
                 rendered_at = excluded.rendered_at",
            )?
            .execute(params![
                book_id,
                chapter as i64,
                voice,
                samples_to_blob(&audio.samples),
                i64::from(audio.rate),
                audio.seconds(),
                now_secs(),
            ])?;
        Ok(())
    }

    /// Which chapters of a book have audio, in reading order.
    pub fn narrated_chapters(&self, book_id: &str) -> Result<Vec<usize>> {
        let mut stmt = self
            .conn
            .prepare_cached("SELECT chapter FROM narration WHERE book_id = ?1 ORDER BY chapter")?;
        let rows = stmt.query_map(params![book_id], |row| Ok(count(row.get(0)?)))?;
        Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
    }

    /// The rate this book's audio is already at, if any of it is. A book
    /// resumed after a voice was swapped is joined at the rate it started at,
    /// rather than changing pitch half way through.
    pub fn narration_rate(&self, book_id: &str) -> Result<Option<u32>> {
        Ok(self
            .conn
            .prepare_cached(
                "SELECT rate FROM narration WHERE book_id = ?1 ORDER BY chapter LIMIT 1",
            )?
            .query_row(params![book_id], |row| Ok(rate_of(row.get(0)?)))
            .optional()?)
    }

    /// Where every spoken span of a chapter sits, in the order it is spoken.
    pub fn timings(&self, book_id: &str, chapter: usize) -> Result<Vec<Timing>> {
        let mut stmt = self.conn.prepare_cached(
            "SELECT \"start\", \"end\", at, seconds FROM narration_timing \
             WHERE book_id = ?1 AND chapter = ?2 ORDER BY idx",
        )?;
        let rows = stmt.query_map(params![book_id, chapter as i64], |row| {
            Ok(Timing {
                start: count(row.get(0)?),
                end: count(row.get(1)?),
                at: row.get(2)?,
                seconds: row.get(3)?,
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
    }

    /// Keep a chapter's timings, replacing whatever was there. Written as one
    /// unit with the audio they address: a chapter whose timings belonged to an
    /// earlier rendering would put the highlight in the wrong place for the
    /// whole chapter.
    pub fn set_timings(&mut self, book_id: &str, chapter: usize, timings: &[Timing]) -> Result<()> {
        if !self.exists(book_id)? {
            return Err(Error::NoSuchBook);
        }
        let tx = self.conn.transaction()?;
        {
            tx.prepare_cached("DELETE FROM narration_timing WHERE book_id = ?1 AND chapter = ?2")?
                .execute(params![book_id, chapter as i64])?;
            let mut stmt = tx.prepare_cached(
                "INSERT INTO narration_timing (book_id, chapter, idx, \"start\", \"end\", at, \
                 seconds) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            )?;
            for (index, timing) in timings.iter().enumerate() {
                stmt.execute(params![
                    book_id,
                    chapter as i64,
                    index as i64,
                    timing.start as i64,
                    timing.end as i64,
                    timing.at,
                    timing.seconds,
                ])?;
            }
        }
        tx.commit()?;
        Ok(())
    }

    /// How far a book's narration has got. A book that has never been narrated
    /// answers [`NarrationState::None`] with its chapter count, which is what
    /// the interface needs to offer to render it.
    pub fn narration_status(&self, book_id: &str) -> Result<NarrationStatus> {
        let total: usize = count(
            self.conn
                .prepare_cached("SELECT chapter_count FROM books WHERE id = ?1")?
                .query_row(params![book_id], |row| row.get(0))
                .optional()?
                .ok_or(Error::NoSuchBook)?,
        );
        let held = self
            .conn
            .prepare_cached(
                "SELECT state, voice, done, total, seconds, message FROM narration_state \
                 WHERE book_id = ?1",
            )?
            .query_row(params![book_id], |row| {
                Ok(NarrationStatus {
                    book_id: book_id.to_string(),
                    state: state_from_row(row.get(0)?),
                    voice: row.get(1)?,
                    done: count(row.get(2)?),
                    total: count(row.get(3)?),
                    seconds: row.get(4)?,
                    message: row.get(5)?,
                })
            })
            .optional()?;

        Ok(held.unwrap_or(NarrationStatus {
            book_id: book_id.to_string(),
            state: NarrationState::None,
            done: 0,
            total,
            seconds: 0.0,
            voice: None,
            message: None,
        }))
    }

    /// Record how far the narration has got. Called after every chapter, which
    /// is what the interface is watching.
    pub fn set_narration_status(&mut self, status: &NarrationStatus) -> Result<()> {
        if !self.exists(&status.book_id)? {
            return Err(Error::NoSuchBook);
        }
        self.conn
            .prepare_cached(
                "INSERT INTO narration_state (book_id, state, voice, done, total, seconds, \
                 message) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7) \
                 ON CONFLICT(book_id) DO UPDATE SET state = excluded.state, \
                 voice = excluded.voice, done = excluded.done, total = excluded.total, \
                 seconds = excluded.seconds, message = excluded.message",
            )?
            .execute(params![
                status.book_id,
                state_name(status.state),
                status.voice,
                status.done as i64,
                status.total as i64,
                status.seconds,
                status.message,
            ])?;
        Ok(())
    }

    /// Throw a book's narration away: every chapter of audio, every timing, and
    /// the record of how far it got.
    pub fn clear_narration(&mut self, book_id: &str) -> Result<()> {
        let tx = self.conn.transaction()?;
        for sql in [
            "DELETE FROM narration WHERE book_id = ?1",
            "DELETE FROM narration_timing WHERE book_id = ?1",
            "DELETE FROM narration_state WHERE book_id = ?1",
        ] {
            tx.prepare_cached(sql)?.execute(params![book_id])?;
        }
        tx.commit()?;
        Ok(())
    }

    /// The same for one chapter, which is what a chapter with nothing left to
    /// say needs when the book is rendered again under different settings.
    pub fn clear_narration_chapter(&mut self, book_id: &str, chapter: usize) -> Result<()> {
        let tx = self.conn.transaction()?;
        for sql in [
            "DELETE FROM narration WHERE book_id = ?1 AND chapter = ?2",
            "DELETE FROM narration_timing WHERE book_id = ?1 AND chapter = ?2",
        ] {
            tx.prepare_cached(sql)?
                .execute(params![book_id, chapter as i64])?;
        }
        tx.commit()?;
        Ok(())
    }

    /* ---- Secrets -------------------------------------------------------- */

    /// Keep a key for a service the reader signed up to.
    ///
    /// There is deliberately no method that lists these and no method that
    /// returns them all: a key is read by the one engine that needs it, by
    /// name. Nothing that crosses to the interface carries a value from this
    /// table — [`Library::has_secret`] answers whether one is set, which is the
    /// only thing a settings sheet has any business knowing.
    pub fn set_secret(&mut self, name: &str, value: &str) -> Result<()> {
        self.conn
            .prepare_cached(
                "INSERT INTO secrets (name, value) VALUES (?1, ?2) \
                 ON CONFLICT(name) DO UPDATE SET value = excluded.value",
            )?
            .execute(params![name, value])?;
        Ok(())
    }

    /// Whether a key is set. The answer the interface is given.
    pub fn has_secret(&self, name: &str) -> Result<bool> {
        Ok(self
            .conn
            .prepare_cached("SELECT 1 FROM secrets WHERE name = ?1")?
            .exists(params![name])?)
    }

    /// The key itself, for the engine that is about to use it.
    pub fn secret(&self, name: &str) -> Result<Option<String>> {
        Ok(self
            .conn
            .prepare_cached("SELECT value FROM secrets WHERE name = ?1")?
            .query_row(params![name], |row| row.get(0))
            .optional()?)
    }

    /// Forget a key, for a reader who has stopped paying for the service.
    pub fn remove_secret(&mut self, name: &str) -> Result<()> {
        self.conn
            .prepare_cached("DELETE FROM secrets WHERE name = ?1")?
            .execute(params![name])?;
        Ok(())
    }

    fn exists(&self, id: &str) -> Result<bool> {
        Ok(self
            .conn
            .prepare_cached("SELECT 1 FROM books WHERE id = ?1")?
            .exists(params![id])?)
    }

    fn progress(&self, id: &str) -> Result<Option<Progress>> {
        Ok(self
            .conn
            .prepare_cached(
                "SELECT chapter, \"offset\", percent, updated_at FROM progress WHERE book_id = ?1",
            )?
            .query_row(params![id], |row| {
                Ok(Progress {
                    chapter: count(row.get(0)?),
                    offset: count(row.get(1)?),
                    percent: row.get(2)?,
                    updated_at: row.get(3)?,
                })
            })
            .optional()?)
    }

    fn resource_uri(&self, book_id: &str, name: &str) -> Result<Option<String>> {
        let found = self
            .conn
            .prepare_cached("SELECT mime, data FROM resources WHERE book_id = ?1 AND name = ?2")?
            .query_row(params![book_id, name], |row| {
                Ok((row.get::<_, String>(0)?, row.get::<_, Vec<u8>>(1)?))
            })
            .optional()?;
        Ok(found.map(|(mime, data)| format!("data:{mime};base64,{}", BASE64.encode(data))))
    }
}

/// The identifier: the first 16 hex characters of the sha256 of the normalised
/// content. Two files that yield the same title, authors and prose are the same
/// book however they were packaged, so reimporting cannot orphan a reader's
/// marks. Each field is length-prefixed so no rearrangement of them collides.
///
/// A comic has no prose to be identified by — every page is an image — so when
/// there is no text at all the source file stands in for it. That is a weaker
/// promise (the same comic repackaged is a second entry) but the only one
/// available, and it applies to no book that could have been stored before it,
/// since a parse with no text was rejected as unreadable.
fn content_id(title: &str, authors: &[String], texts: &[String], source: &[u8]) -> String {
    let mut hasher = Sha256::new();
    let mut field = |bytes: &[u8]| {
        hasher.update((bytes.len() as u64).to_le_bytes());
        hasher.update(bytes);
    };
    field(title.as_bytes());
    field(&(authors.len() as u64).to_le_bytes());
    for author in authors {
        field(author.as_bytes());
    }
    if texts.iter().all(|text| text.trim().is_empty()) {
        field(source);
    }
    field(&(texts.len() as u64).to_le_bytes());
    for text in texts {
        field(text.as_bytes());
    }
    let digest = hasher.finalize();
    let mut id = String::with_capacity(16);
    for byte in digest.iter().take(8) {
        id.push(hex_digit(byte >> 4));
        id.push(hex_digit(byte & 0xF));
    }
    id
}

fn hex_digit(nibble: u8) -> char {
    char::from_digit(nibble as u32, 16).unwrap_or('0')
}

/// Reduce a reader's query to a single FTS5 phrase. Everything that is not a
/// letter or a digit is a separator — which is also how the index tokenises —
/// so the result can never carry quoting or operator syntax.
fn fts_phrase(query: &str) -> Option<String> {
    let mut phrase = String::with_capacity(query.len() + 2);
    phrase.push('"');
    let mut empty = true;
    for token in query.split(|c: char| !c.is_alphanumeric()) {
        if token.is_empty() {
            continue;
        }
        if !empty {
            phrase.push(' ');
        }
        phrase.push_str(token);
        empty = false;
    }
    if empty {
        return None;
    }
    phrase.push('"');
    Some(phrase)
}

/// Fallback excerpt for a hit the scratch index declined to snip.
fn head_of(text: &str) -> String {
    let mut out: String = text.chars().take(120).collect();
    if text.chars().nth(120).is_some() {
        out.push('…');
    }
    out
}

fn summary_from_row(row: &Row) -> rusqlite::Result<BookSummary> {
    Ok(BookSummary {
        id: row.get(0)?,
        title: row.get(1)?,
        authors: json_from(&row.get::<_, String>(2)?),
        format: format_from_name(&row.get::<_, String>(3)?),
        language: row.get(4)?,
        chapter_count: count(row.get(5)?),
        char_count: count(row.get(6)?),
        added_at: row.get(7)?,
        source: row.get(8)?,
        has_cover: row.get(9)?,
        progress: match row.get::<_, Option<i64>>(10)? {
            Some(chapter) => Some(Progress {
                chapter: count(chapter),
                offset: count(row.get(11)?),
                percent: row.get(12)?,
                updated_at: row.get(13)?,
            }),
            None => None,
        },
    })
}

fn count(value: i64) -> usize {
    value.max(0) as usize
}

/// Seconds to whole minutes, rounded. A day's reading is totalled before it is
/// converted, so a run of short sittings is not rounded away one at a time.
fn minutes_of(seconds: i64) -> i64 {
    (seconds.max(0) + 30) / 60
}

/// The longest run of consecutive days in an ascending list of them. A gap of
/// one day ends the run: this is a record of reading, not an encouragement.
fn longest_streak(days: &[LogDay]) -> usize {
    let mut longest = 0usize;
    let mut run = 0usize;
    let mut previous: Option<i64> = None;
    for entry in days {
        run = match previous {
            Some(before) if entry.day == before + 1 => run + 1,
            Some(before) if entry.day == before => run,
            _ => 1,
        };
        longest = longest.max(run);
        previous = Some(entry.day);
    }
    longest
}

fn now_secs() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or_default()
}

fn json_or<T: serde::Serialize>(value: &T, fallback: &str) -> String {
    serde_json::to_string(value).unwrap_or_else(|_| fallback.to_string())
}

fn json_from<T: serde::de::DeserializeOwned + Default>(text: &str) -> T {
    serde_json::from_str(text).unwrap_or_default()
}

/// The format's wire name, taken from its own serialisation so the library file
/// and the interface never disagree about what an EPUB is called.
fn format_name(format: Format) -> String {
    match serde_json::to_value(format) {
        Ok(serde_json::Value::String(name)) => name,
        _ => "unknown".to_string(),
    }
}

fn format_from_name(name: &str) -> Format {
    serde_json::from_value(serde_json::Value::String(name.to_string())).unwrap_or(Format::Unknown)
}

/// The ink's wire name, taken from its own serialisation, so the library file
/// and the interface never disagree about what verdigris is called.
fn ink_name(ink: MarkerInk) -> String {
    match serde_json::to_value(ink) {
        Ok(serde_json::Value::String(name)) => name,
        _ => "rubric".to_string(),
    }
}

/// An ink as the file holds it. A name this version does not know is rubric,
/// not an error: a library written by a later version has to open, and a mark
/// in an ink we cannot draw is still a mark.
fn ink_from_row(name: Option<String>) -> MarkerInk {
    name.map(|name| {
        serde_json::from_value(serde_json::Value::String(name)).unwrap_or(MarkerInk::Rubric)
    })
    .unwrap_or_default()
}

/// The narration state's wire name, taken from its own serialisation so the
/// library file and the interface never disagree about what "rendering" is
/// called.
fn state_name(state: NarrationState) -> String {
    match serde_json::to_value(state) {
        Ok(serde_json::Value::String(name)) => name,
        _ => "none".to_string(),
    }
}

/// A state as the file holds it. A name this version does not know means no
/// narration rather than an error: a library written by a later version has to
/// open, and the worst that follows is an offer to render the book again.
fn state_from_row(name: String) -> NarrationState {
    serde_json::from_value(serde_json::Value::String(name)).unwrap_or(NarrationState::None)
}

/// A sample rate as the file holds it. Negative or absurd is no rate at all,
/// which [`Pcm`] already treats as a duration of zero rather than a division.
fn rate_of(value: i64) -> u32 {
    u32::try_from(value).unwrap_or_default()
}

/// Samples to the blob the file holds: signed 16-bit, little-endian.
fn samples_to_blob(samples: &[i16]) -> Vec<u8> {
    let mut blob = Vec::with_capacity(samples.len() * 2);
    for sample in samples {
        blob.extend_from_slice(&sample.to_le_bytes());
    }
    blob
}

/// And back. An odd trailing byte is a truncated write, not half a sample, so
/// it is dropped rather than read as one.
fn samples_from_blob(blob: &[u8]) -> Vec<i16> {
    blob.chunks_exact(2)
        .map(|pair| i16::from_le_bytes([pair[0], pair[1]]))
        .collect()
}

/// Add any column in [`ADDED_COLUMNS`] the file does not have yet.
fn widen(conn: &Connection) -> Result<()> {
    for (table, column, statement) in ADDED_COLUMNS {
        if !has_column(conn, table, column)? {
            conn.execute(statement, [])?;
        }
    }
    Ok(())
}

/// Whether a table already carries a column. `PRAGMA table_info` takes no
/// parameters, so the table is named by interpolation — the names come from
/// [`ADDED_COLUMNS`], which is a constant in this file.
fn has_column(conn: &Connection, table: &str, column: &str) -> Result<bool> {
    let mut stmt = conn.prepare(&format!("PRAGMA table_info({table})"))?;
    let mut rows = stmt.query([])?;
    while let Some(row) = rows.next()? {
        if row.get::<_, String>(1)? == column {
            return Ok(true);
        }
    }
    Ok(false)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Chapter, Resource};

    const START: char = '\u{2}';
    const END: char = '\u{3}';

    fn chapter(id: &str, title: &str, body: &str) -> Chapter {
        Chapter {
            id: id.to_string(),
            title: Some(title.to_string()),
            html: format!("<p>{body}</p>"),
        }
    }

    fn book(title: &str, chapters: Vec<Chapter>) -> ParsedBook {
        ParsedBook {
            meta: BookMeta {
                title: title.to_string(),
                authors: vec!["Lewis Carroll".to_string()],
                language: Some("en".to_string()),
                publisher: Some("Macmillan".to_string()),
                description: None,
                published: Some("1865".to_string()),
                identifier: Some("urn:test:1".to_string()),
            },
            format: crate::Format::Epub,
            toc: vec![TocEntry {
                title: "One".to_string(),
                chapter: 0,
                anchor: Some("top".to_string()),
                children: vec![],
            }],
            chapters,
            cover: Some(Resource {
                name: "cover.png".to_string(),
                mime: "image/png".to_string(),
                data: vec![0x89, b'P', b'N', b'G'],
            }),
            resources: vec![],
        }
    }

    fn sample() -> ParsedBook {
        book(
            "Alice's Adventures",
            vec![
                chapter(
                    "c1",
                    "Down the Rabbit-Hole",
                    "Alice was beginning to get very tired of sitting by her sister on the bank, \
                     and of having nothing to do.",
                ),
                chapter(
                    "c2",
                    "The Pool of Tears",
                    "Curiouser and curiouser! cried Alice, so much surprised that she forgot \
                     how to speak good English.",
                ),
            ],
        )
    }

    fn highlight(id: &str, book_id: &str) -> Highlight {
        Highlight {
            id: id.to_string(),
            book_id: book_id.to_string(),
            chapter: 1,
            start: 4,
            end: 13,
            text: "curiouser".to_string(),
            note: None,
            ink: MarkerInk::Rubric,
            created_at: 1_700_000_000,
        }
    }

    fn bookmark(id: &str, book_id: &str) -> Bookmark {
        Bookmark {
            id: id.to_string(),
            book_id: book_id.to_string(),
            chapter: 1,
            offset: 120,
            label: "Curiouser and curiouser".to_string(),
            created_at: 1_700_000_000,
        }
    }

    /// One page of a comic. Not a real PNG — nothing in the engine decodes it —
    /// but distinct per page, so the reading order can be checked.
    fn page_bytes(page: usize) -> Vec<u8> {
        let mut data = b"\x89PNG".to_vec();
        data.extend_from_slice(format!(" page {page}").as_bytes());
        data
    }

    /// A comic archive built member by member, so the test depends on no file
    /// we did not write here. The pages go in back to front and unpadded, so
    /// only a natural sort of the names recovers the reading order.
    fn comic(pages: usize) -> Vec<u8> {
        use std::io::Write;
        let options = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Stored);
        let mut writer = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
        for page in (1..=pages).rev() {
            writer
                .start_file(format!("page{page}.png"), options)
                .expect("member starts");
            writer.write_all(&page_bytes(page)).expect("member writes");
        }
        writer.finish().expect("archive finishes").into_inner()
    }

    #[test]
    fn a_book_comes_back_as_it_went_in() {
        let mut library = Library::open_in_memory().expect("library opens");
        let parsed = sample();
        let id = library.insert(&parsed, "alice.epub", b"").expect("insert");
        assert_eq!(id.len(), 16);
        assert!(id.chars().all(|c| c.is_ascii_hexdigit()));

        let summary = library.summary(&id).expect("summary");
        assert_eq!(summary.title, "Alice's Adventures");
        assert_eq!(summary.authors, vec!["Lewis Carroll".to_string()]);
        assert_eq!(summary.format, crate::Format::Epub);
        assert_eq!(summary.language.as_deref(), Some("en"));
        assert_eq!(summary.chapter_count, 2);
        assert_eq!(summary.source, "alice.epub");
        assert!(summary.has_cover);
        assert!(summary.progress.is_none());
        assert!(summary.char_count > 100);

        let manifest = library.manifest(&id).expect("manifest");
        assert_eq!(manifest.meta.publisher.as_deref(), Some("Macmillan"));
        assert_eq!(manifest.chapter_titles.len(), 2);
        assert_eq!(
            manifest.chapter_titles[1].as_deref(),
            Some("The Pool of Tears")
        );
        assert_eq!(manifest.toc.len(), 1);
        assert_eq!(manifest.toc[0].anchor.as_deref(), Some("top"));
        assert_eq!(
            manifest.chapter_lengths[0],
            text_of(&parsed.chapters[0].html).chars().count()
        );

        let html = library.chapter_html(&id, 0).expect("chapter");
        assert!(html.contains("Alice was beginning"));
        assert_eq!(
            library.cover(&id).expect("cover"),
            Some(("image/png".to_string(), vec![0x89, b'P', b'N', b'G']))
        );
    }

    #[test]
    fn the_index_is_newest_first() {
        let mut library = Library::open_in_memory().expect("library opens");
        let first = library
            .insert(&sample(), "alice.epub", b"")
            .expect("insert");
        let second = library
            .insert(
                &book(
                    "Sylvie and Bruno",
                    vec![chapter("c1", "One", "A long tale.")],
                ),
                "sylvie.epub",
                b"",
            )
            .expect("insert");
        let listed: Vec<String> = library
            .list()
            .expect("list")
            .into_iter()
            .map(|s| s.id)
            .collect();
        assert_eq!(listed, vec![second, first]);
    }

    #[test]
    fn reimporting_keeps_the_readers_marks() {
        let mut library = Library::open_in_memory().expect("library opens");
        let id = library
            .insert(&sample(), "alice.epub", b"")
            .expect("insert");
        library
            .set_progress(
                &id,
                Progress {
                    chapter: 1,
                    offset: 40,
                    percent: 0.5,
                    updated_at: 1_700_000_100,
                },
            )
            .expect("progress");
        library.add_highlight(&highlight("h1", &id)).expect("mark");

        let again = library
            .insert(&sample(), "a-different-name.epub", b"")
            .expect("reinsert");
        assert_eq!(again, id);
        assert_eq!(library.list().expect("list").len(), 1);

        let summary = library.summary(&id).expect("summary");
        assert_eq!(summary.source, "alice.epub");
        let progress = summary.progress.expect("progress survived");
        assert_eq!(progress.chapter, 1);
        assert_eq!(progress.offset, 40);
        assert_eq!(library.highlights(&id).expect("marks").len(), 1);

        let hits = library.search("curiouser", None).expect("search");
        assert_eq!(hits.len(), 1, "reimport must not double the index");
    }

    #[test]
    fn the_id_follows_the_content_not_the_packaging() {
        let mut library = Library::open_in_memory().expect("library opens");
        let plain = library
            .insert(&sample(), "alice.epub", b"")
            .expect("insert");

        let mut restyled = sample();
        for chapter in &mut restyled.chapters {
            chapter.html = chapter.html.replace("<p>", "<p id=\"x\"><em></em>");
        }
        assert_eq!(
            library.insert(&restyled, "alice.fb2", b"").expect("insert"),
            plain,
            "markup differences are not a different book"
        );

        let mut retitled = sample();
        retitled.meta.title = "Alice in Wonderland".to_string();
        assert_ne!(
            library
                .insert(&retitled, "other.epub", b"")
                .expect("insert"),
            plain
        );
    }

    #[test]
    fn progress_round_trips_and_replaces() {
        let mut library = Library::open_in_memory().expect("library opens");
        let id = library
            .insert(&sample(), "alice.epub", b"")
            .expect("insert");
        assert!(library.manifest(&id).expect("manifest").progress.is_none());

        for (chapter, offset, percent) in [(0usize, 12usize, 0.1f64), (1, 300, 0.87)] {
            library
                .set_progress(
                    &id,
                    Progress {
                        chapter,
                        offset,
                        percent,
                        updated_at: 1_700_000_000 + chapter as i64,
                    },
                )
                .expect("progress");
            let stored = library
                .manifest(&id)
                .expect("manifest")
                .progress
                .expect("progress");
            assert_eq!(stored.chapter, chapter);
            assert_eq!(stored.offset, offset);
            assert!((stored.percent - percent).abs() < f64::EPSILON);
        }
    }

    #[test]
    fn marks_are_added_annotated_and_removed() {
        let mut library = Library::open_in_memory().expect("library opens");
        let id = library
            .insert(&sample(), "alice.epub", b"")
            .expect("insert");

        library.add_highlight(&highlight("h1", &id)).expect("add");
        let mut second = highlight("h2", &id);
        second.chapter = 0;
        second.start = 0;
        second.text = "Alice".to_string();
        library.add_highlight(&second).expect("add");

        let marks = library.highlights(&id).expect("marks");
        assert_eq!(marks.len(), 2);
        assert_eq!(marks[0].id, "h2", "marks read in reading order");
        assert_eq!(marks[1].start, 4);
        assert_eq!(marks[1].end, 13);
        assert!(marks[1].note.is_none());

        library.set_note("h1", Some("the best word")).expect("note");
        let noted = library.highlights(&id).expect("marks");
        assert_eq!(noted[1].note.as_deref(), Some("the best word"));
        library.set_note("h1", None).expect("note");
        assert!(library.highlights(&id).expect("marks")[1].note.is_none());

        library.remove_highlight("h1").expect("remove");
        let left = library.highlights(&id).expect("marks");
        assert_eq!(left.len(), 1);
        assert_eq!(left[0].id, "h2");
        assert!(matches!(
            library.set_note("h1", Some("gone")),
            Err(Error::NoSuchBook)
        ));
    }

    #[test]
    fn a_mark_keeps_the_ink_it_was_made_in() {
        let mut library = Library::open_in_memory().expect("library opens");
        let id = library
            .insert(&sample(), "alice.epub", b"")
            .expect("insert");

        let mut first = highlight("h1", &id);
        library.add_highlight(&first).expect("add");
        assert_eq!(
            library.highlights(&id).expect("marks")[0].ink,
            MarkerInk::Rubric,
            "a mark made with nothing said about it is vermilion"
        );

        for ink in [
            MarkerInk::Ochre,
            MarkerInk::Verdigris,
            MarkerInk::Azure,
            MarkerInk::Rubric,
        ] {
            first.ink = ink;
            library.add_highlight(&first).expect("add");
            assert_eq!(library.highlights(&id).expect("marks")[0].ink, ink);
        }

        let mut second = highlight("h2", &id);
        second.chapter = 0;
        second.start = 0;
        second.text = "Alice".to_string();
        second.ink = MarkerInk::Verdigris;
        library.add_highlight(&second).expect("add");

        library.set_ink("h2", MarkerInk::Azure).expect("recolour");
        let marks = library.highlights(&id).expect("marks");
        assert_eq!(marks[0].id, "h2");
        assert_eq!(marks[0].ink, MarkerInk::Azure);
        assert_eq!(marks[0].start, 0, "an ink change does not move the mark");
        assert_eq!(marks[0].text, "Alice");
        assert_eq!(marks[1].ink, MarkerInk::Rubric, "one mark at a time");

        // An ink and a note are separate hands; neither erases the other.
        library.set_note("h2", Some("a doubt")).expect("note");
        let noted = library.highlights(&id).expect("marks");
        assert_eq!(noted[0].ink, MarkerInk::Azure);
        assert_eq!(noted[0].note.as_deref(), Some("a doubt"));

        assert!(matches!(
            library.set_ink("nope", MarkerInk::Ochre),
            Err(Error::NoSuchBook)
        ));
    }

    /// The other half of the migration: a library written before inks existed
    /// opens, and every mark in it keeps its colour by keeping the only colour
    /// there was.
    #[test]
    fn a_mark_made_before_there_were_inks_is_vermilion() {
        let dir = std::env::temp_dir().join(format!("rubric-ink-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("scratch directory");
        let path = dir.join("library.sqlite");
        let _ = std::fs::remove_file(&path);

        let id = {
            let mut library = Library::open(&path).expect("library opens");
            let id = library
                .insert(&sample(), "alice.epub", b"")
                .expect("insert");
            let mut mark = highlight("h1", &id);
            mark.ink = MarkerInk::Azure;
            library.add_highlight(&mark).expect("mark");

            // Narrow the table back to what a version-2 library held: the same
            // rows, and no ink column at all.
            library
                .conn
                .execute_batch(
                    "CREATE TABLE narrow AS SELECT id, book_id, chapter, \"start\", \"end\", \
                     text, note, created_at FROM highlights; \
                     DROP TABLE highlights; \
                     ALTER TABLE narrow RENAME TO highlights;",
                )
                .expect("table narrows");
            library
                .conn
                .pragma_update(None, "user_version", 2)
                .expect("version");
            id
        };

        let mut library = Library::open(&path).expect("library reopens");
        let marks = library.highlights(&id).expect("marks");
        assert_eq!(marks.len(), 1, "the mark itself survived");
        assert_eq!(marks[0].text, "curiouser");
        assert_eq!(marks[0].ink, MarkerInk::Rubric);

        // The added column is a real one: it takes an ink and gives it back.
        library.set_ink("h1", MarkerInk::Ochre).expect("recolour");
        assert_eq!(
            library.highlights(&id).expect("marks")[0].ink,
            MarkerInk::Ochre
        );

        // And a pigment from a version that keeps more of them than this one
        // reads as rubric rather than refusing to open the library.
        library
            .conn
            .execute("UPDATE highlights SET ink = 'orpiment'", [])
            .expect("a later version wrote here");
        assert_eq!(
            library.highlights(&id).expect("marks")[0].ink,
            MarkerInk::Rubric
        );

        drop(library);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn search_marks_the_match_in_the_excerpt() {
        let mut library = Library::open_in_memory().expect("library opens");
        let id = library
            .insert(&sample(), "alice.epub", b"")
            .expect("insert");

        let hits = library
            .search("sitting by her sister", None)
            .expect("search");
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].book_id, id);
        assert_eq!(hits[0].book_title, "Alice's Adventures");
        assert_eq!(hits[0].chapter, 0);
        assert_eq!(
            hits[0].chapter_title.as_deref(),
            Some("Down the Rabbit-Hole")
        );
        let excerpt = &hits[0].excerpt;
        let start = excerpt.find(START).expect("start delimiter");
        let end = excerpt.find(END).expect("end delimiter");
        assert!(start < end);
        assert_eq!(&excerpt[start + 1..end], "sitting by her sister");
        assert!(!excerpt.contains('<'));
    }

    #[test]
    fn search_is_scoped_folded_and_unbreakable() {
        let mut library = Library::open_in_memory().expect("library opens");
        let alice = library
            .insert(&sample(), "alice.epub", b"")
            .expect("insert");
        let other = library
            .insert(
                &book(
                    "A Tangled Tale",
                    vec![chapter("c1", "Knot I", "Alice is not in this book at all.")],
                ),
                "tangled.epub",
                b"",
            )
            .expect("insert");

        assert_eq!(library.search("Alice", None).expect("search").len(), 3);
        assert_eq!(
            library.search("Alice", Some(&other)).expect("search").len(),
            1
        );
        assert!(library
            .search("Alice", Some("no-such-book"))
            .expect("search")
            .is_empty());
        assert_eq!(library.search("ALICE", None).expect("search").len(), 3);
        assert_eq!(
            library
                .search("rabbit-hole", Some(&alice))
                .ok()
                .map(|h| h.len()),
            Some(0),
            "the phrase is searched in the prose, not in chapter titles"
        );

        for hostile in [
            "\"",
            "curiouser\"",
            "*",
            "NEAR(a b)",
            "a OR b",
            "'",
            ")(",
            "  ",
            "…",
        ] {
            library
                .search(hostile, None)
                .unwrap_or_else(|e| panic!("{hostile:?} became a syntax error: {e}"));
        }
        assert!(library.search("", None).expect("search").is_empty());
        assert_eq!(
            library.search("\"tired\"", None).expect("search").len(),
            1,
            "quotes are separators, not syntax"
        );
    }

    #[test]
    fn search_does_not_cross_a_chapter_boundary() {
        let mut library = Library::open_in_memory().expect("library opens");
        library
            .insert(&sample(), "alice.epub", b"")
            .expect("insert");
        assert!(library
            .search("nothing to do Curiouser", None)
            .expect("search")
            .is_empty());
    }

    #[test]
    fn removing_a_book_takes_everything_with_it() {
        let mut library = Library::open_in_memory().expect("library opens");
        let id = library
            .insert(&sample(), "alice.epub", b"")
            .expect("insert");
        library
            .set_progress(
                &id,
                Progress {
                    chapter: 0,
                    offset: 1,
                    percent: 0.01,
                    updated_at: 1,
                },
            )
            .expect("progress");
        library.add_highlight(&highlight("h1", &id)).expect("mark");
        library.add_bookmark(&bookmark("m1", &id)).expect("place");
        library.log_reading(&id, 300).expect("log");

        library.remove(&id).expect("remove");
        assert!(library.list().expect("list").is_empty());
        assert!(library.bookmarks(&id).expect("bookmarks").is_empty());
        assert!(matches!(library.summary(&id), Err(Error::NoSuchBook)));
        assert!(library.highlights(&id).expect("marks").is_empty());
        assert!(library
            .search("curiouser", None)
            .expect("search")
            .is_empty());
        assert!(matches!(library.remove(&id), Err(Error::NoSuchBook)));

        let counts: [i64; 7] = [
            "chapters",
            "resources",
            "progress",
            "search_map",
            "bookmarks",
            "documents",
            "reading_log",
        ]
        .map(|table| {
            library
                .conn
                .query_row(&format!("SELECT count(*) FROM {table}"), [], |row| {
                    row.get(0)
                })
                .unwrap_or(-1)
        });
        assert_eq!(counts, [0; 7]);

        let again = library
            .insert(&sample(), "alice.epub", b"")
            .expect("reinsert");
        assert_eq!(again, id);
        assert_eq!(
            library.search("curiouser", None).expect("search").len(),
            1,
            "the index must not remember the deleted rows"
        );
    }

    #[test]
    fn only_the_resources_a_chapter_uses_are_inlined() {
        let mut library = Library::open_in_memory().expect("library opens");
        let mut parsed = sample();
        parsed.chapters[0].html = "<p>A plate: <img src=\"res:plate.png\" alt=\"a\"> \
             and <a href=\"res:c2#tears\">later</a>, and <img src=\"res:gone.png\">.</p>"
            .to_string();
        parsed.resources = vec![
            Resource {
                name: "plate.png".to_string(),
                mime: "image/png".to_string(),
                data: vec![1, 2, 3],
            },
            Resource {
                name: "unused.png".to_string(),
                mime: "image/png".to_string(),
                data: vec![9, 9, 9],
            },
        ];
        let id = library.insert(&parsed, "alice.epub", b"").expect("insert");

        let html = library.chapter_html(&id, 0).expect("chapter");
        assert!(
            html.contains("src=\"data:image/png;base64,AQID\""),
            "{html}"
        );
        assert!(!html.contains("CQkJ"), "an unused resource was inlined");
        assert!(
            html.contains("href=\"res:c2#tears\""),
            "a chapter link is not a resource: {html}"
        );
        assert!(
            html.contains("src=\"res:gone.png\""),
            "a missing resource is left for the reading view: {html}"
        );
        assert!(library.chapter_html(&id, 1).expect("chapter").len() > 10);
    }

    #[test]
    fn a_whole_book_of_real_prose_searches_and_totals() {
        const ALICE: &str = include_str!("../tests/fixtures/alice.txt");
        let chapters: Vec<Chapter> = ALICE
            .split("\r\n\r\n")
            .filter(|p| !p.trim().is_empty())
            .enumerate()
            .map(|(i, paragraph)| Chapter {
                id: format!("p{i}"),
                title: None,
                html: format!(
                    "<p>{}</p>",
                    paragraph.replace('&', "&amp;").replace('<', "&lt;")
                ),
            })
            .collect();
        assert!(
            chapters.len() > 100,
            "the fixture split into {} parts",
            chapters.len()
        );

        let mut library = Library::open_in_memory().expect("library opens");
        let id = library
            .insert(
                &book("Alice's Adventures in Wonderland", chapters),
                "alice.txt",
                b"",
            )
            .expect("insert");

        let summary = library.summary(&id).expect("summary");
        let manifest = library.manifest(&id).expect("manifest");
        assert_eq!(manifest.chapter_lengths.len(), summary.chapter_count);
        assert_eq!(
            manifest.chapter_lengths.iter().sum::<usize>(),
            summary.char_count,
            "the folio has to add up"
        );

        let hits = library
            .search("beginning to get very tired", Some(&id))
            .expect("search");
        assert_eq!(hits.len(), 1);
        assert!(hits[0]
            .excerpt
            .contains(&format!("{START}beginning to get very tired{END}")));
        assert!(library
            .search("zzzznotinthisbook", None)
            .expect("search")
            .is_empty());
    }

    #[test]
    fn settings_are_stored_and_replaced() {
        let mut library = Library::open_in_memory().expect("library opens");
        assert!(library.setting("stock").expect("setting").is_none());
        library.set_setting("stock", "night").expect("set");
        library.set_setting("face", "vollkorn").expect("set");
        assert_eq!(
            library.setting("stock").expect("setting").as_deref(),
            Some("night")
        );
        library.set_setting("stock", "dusk").expect("set");
        assert_eq!(
            library.setting("stock").expect("setting").as_deref(),
            Some("dusk")
        );
        assert_eq!(
            library.setting("face").expect("setting").as_deref(),
            Some("vollkorn")
        );
    }

    #[test]
    fn a_comic_stores_as_pages_and_keeps_its_file() {
        let mut library = Library::open_in_memory().expect("library opens");
        let bytes = comic(12);
        assert_eq!(
            crate::detect::detect(&bytes, "Krazy Kat 3.cbz"),
            Format::Cbz,
            "a zip of images is a comic"
        );
        let parsed =
            crate::formats::parse(Format::Cbz, &bytes, "Krazy Kat 3.cbz").expect("comic parses");
        let id = library
            .insert(&parsed, "Krazy Kat 3.cbz", &bytes)
            .expect("insert");

        let summary = library.summary(&id).expect("summary");
        assert_eq!(summary.format, Format::Cbz);
        assert_eq!(summary.title, "Krazy Kat 3");
        assert_eq!(summary.chapter_count, 12);
        assert!(summary.has_cover);
        assert_eq!(
            library.cover(&id).expect("cover"),
            Some(("image/png".to_string(), page_bytes(1)))
        );

        // Page 2 before page 10, and each page arrives as the one image the
        // reading view has to draw.
        for page in 1..=12 {
            let html = library.chapter_html(&id, page - 1).expect("page");
            let uri = format!("data:image/png;base64,{}", BASE64.encode(page_bytes(page)));
            assert_eq!(html, format!("<img src=\"{uri}\">"), "page {page}");
        }

        let (mime, file) = library
            .document(&id)
            .expect("document")
            .expect("a comic is kept whole");
        assert_eq!(mime, "application/vnd.comicbook+zip");
        assert_eq!(file, bytes);

        library.remove(&id).expect("remove");
        assert!(library.document(&id).expect("document").is_none());
    }

    #[test]
    fn only_a_shown_format_keeps_its_file() {
        let mut library = Library::open_in_memory().expect("library opens");
        let epub = library
            .insert(&sample(), "alice.epub", b"PK\x03\x04 an epub")
            .expect("insert");
        assert!(
            library.document(&epub).expect("document").is_none(),
            "keeping an epub whole would double the library for nothing"
        );

        let mut scanned = sample();
        scanned.format = Format::Pdf;
        scanned.meta.title = "Alice, Photographed".to_string();
        let pdf = library
            .insert(&scanned, "alice.pdf", b"%PDF-1.7 a scan")
            .expect("insert");
        assert_eq!(
            library.document(&pdf).expect("document"),
            Some(("application/pdf".to_string(), b"%PDF-1.7 a scan".to_vec()))
        );
        assert!(library
            .document("no-such-book")
            .expect("document")
            .is_none());
    }

    /// Two comics can share a title — it comes off the filename — and neither
    /// has a word of prose to tell them apart, so the file has to.
    #[test]
    fn two_comics_with_the_same_name_are_two_books() {
        let mut library = Library::open_in_memory().expect("library opens");
        let (first, second) = (comic(3), comic(4));
        let one = crate::formats::parse(Format::Cbz, &first, "01.cbz").expect("parses");
        let two = crate::formats::parse(Format::Cbz, &second, "01.cbz").expect("parses");
        assert_eq!(one.meta.title, two.meta.title);

        let one = library.insert(&one, "01.cbz", &first).expect("insert");
        let two = library.insert(&two, "01.cbz", &second).expect("insert");
        assert_ne!(one, two);
        assert_eq!(library.list().expect("list").len(), 2);
    }

    #[test]
    fn bookmarks_are_placed_read_in_order_and_removed() {
        let mut library = Library::open_in_memory().expect("library opens");
        let id = library
            .insert(&sample(), "alice.epub", b"")
            .expect("insert");

        library.add_bookmark(&bookmark("m1", &id)).expect("place");
        let mut earlier = bookmark("m2", &id);
        earlier.chapter = 0;
        earlier.offset = 12;
        earlier.label = "Alice was beginning".to_string();
        library.add_bookmark(&earlier).expect("place");

        let placed = library.bookmarks(&id).expect("bookmarks");
        assert_eq!(placed.len(), 2);
        assert_eq!(placed[0].id, "m2", "bookmarks read in reading order");
        assert_eq!(placed[0].label, "Alice was beginning");
        assert_eq!(placed[1].chapter, 1);
        assert_eq!(placed[1].offset, 120);
        assert_eq!(placed[1].created_at, 1_700_000_000);

        // A bookmark is not a highlight: the two lists do not see each other.
        library.add_highlight(&highlight("h1", &id)).expect("mark");
        assert_eq!(library.bookmarks(&id).expect("bookmarks").len(), 2);
        assert_eq!(library.highlights(&id).expect("marks").len(), 1);

        library.remove_bookmark("m1").expect("remove");
        let left = library.bookmarks(&id).expect("bookmarks");
        assert_eq!(left.len(), 1);
        assert_eq!(left[0].id, "m2");
        library.remove_bookmark("m1").expect("removing nothing");
        assert!(matches!(
            library.add_bookmark(&bookmark("m3", "nope")),
            Err(Error::NoSuchBook)
        ));
    }

    #[test]
    fn reading_time_accumulates_into_the_day_it_happened() {
        let mut library = Library::open_in_memory().expect("library opens");
        let alice = library
            .insert(&sample(), "alice.epub", b"")
            .expect("insert");
        let sylvie = library
            .insert(
                &book(
                    "Sylvie and Bruno",
                    vec![chapter("c1", "One", "A long tale.")],
                ),
                "sylvie.epub",
                b"",
            )
            .expect("insert");

        for (day, id, seconds) in [
            (100, &alice, 600),
            (100, &alice, 300),
            (100, &sylvie, 60),
            (101, &alice, 90),
        ] {
            library.log_reading_on(day, id, seconds).expect("log");
        }
        library
            .log_reading_on(101, &alice, 0)
            .expect("nothing read");
        library.log_reading_on(101, &alice, -5).expect("nor that");

        let log = library.reading_log().expect("log");
        assert_eq!(log.days.len(), 2);
        assert_eq!(log.days[0].day, 100);
        assert_eq!(log.days[0].minutes, 16, "both books, both sittings");
        assert_eq!(log.days[1].day, 101);
        assert_eq!(log.days[1].minutes, 2, "ninety seconds rounds up");
        assert_eq!(log.total_minutes, 18);
        assert_eq!(
            log.total_minutes,
            log.days.iter().map(|d| d.minutes).sum::<i64>()
        );

        assert!(matches!(
            library.log_reading("nope", 60),
            Err(Error::NoSuchBook)
        ));

        // The public method writes today, whatever today is when this runs.
        library.log_reading(&alice, 120).expect("log");
        let today = now_secs() / DAY_SECONDS;
        let log = library.reading_log().expect("log");
        assert!(log.days.iter().any(|d| d.day == today && d.minutes == 2));
    }

    #[test]
    fn a_streak_is_the_longest_run_of_days_without_a_gap() {
        let mut library = Library::open_in_memory().expect("library opens");
        let id = library
            .insert(&sample(), "alice.epub", b"")
            .expect("insert");
        assert_eq!(library.reading_log().expect("log").streak, 0);

        for day in [10, 11, 12, 20, 30, 31] {
            library.log_reading_on(day, &id, 300).expect("log");
        }
        let log = library.reading_log().expect("log");
        assert_eq!(log.streak, 3, "the gap after day 12 ends the run");
        assert_eq!(log.days.len(), 6);

        // Filling the gap joins the two runs into one.
        for day in [13, 14, 15, 16, 17, 18, 19] {
            library.log_reading_on(day, &id, 300).expect("log");
        }
        assert_eq!(library.reading_log().expect("log").streak, 11);
    }

    #[test]
    fn the_log_counts_books_begun_and_books_finished() {
        let mut library = Library::open_in_memory().expect("library opens");
        let alice = library
            .insert(&sample(), "alice.epub", b"")
            .expect("insert");
        let sylvie = library
            .insert(
                &book(
                    "Sylvie and Bruno",
                    vec![chapter("c1", "One", "A long tale.")],
                ),
                "sylvie.epub",
                b"",
            )
            .expect("insert");

        let log = library.reading_log().expect("log");
        assert_eq!(log.books_started, 0);
        assert_eq!(log.books_finished, 0);

        // Opened but not read into: not yet started.
        library
            .set_progress(
                &alice,
                Progress {
                    chapter: 0,
                    offset: 0,
                    percent: 0.0,
                    updated_at: 1,
                },
            )
            .expect("progress");
        assert_eq!(library.reading_log().expect("log").books_started, 0);

        for (id, percent) in [(&alice, 0.5), (&sylvie, 0.98)] {
            library
                .set_progress(
                    id,
                    Progress {
                        chapter: 0,
                        offset: 1,
                        percent,
                        updated_at: 2,
                    },
                )
                .expect("progress");
        }
        let log = library.reading_log().expect("log");
        assert_eq!(log.books_started, 2);
        assert_eq!(log.books_finished, 1);

        // The last percent of a book is acknowledgements; finishing is 0.97.
        library
            .set_progress(
                &alice,
                Progress {
                    chapter: 1,
                    offset: 9,
                    percent: FINISHED_PERCENT,
                    updated_at: 3,
                },
            )
            .expect("progress");
        assert_eq!(library.reading_log().expect("log").books_finished, 2);
    }

    /// The migration itself: a file written before these tables existed opens,
    /// keeps everything it held, and gains the new ones.
    #[test]
    fn a_library_from_an_earlier_version_opens_and_gains_the_new_tables() {
        let dir = std::env::temp_dir().join(format!("rubric-migrate-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("scratch directory");
        let path = dir.join("library.sqlite");
        let _ = std::fs::remove_file(&path);

        let id = {
            let mut library = Library::open(&path).expect("library opens");
            let id = library
                .insert(&sample(), "alice.epub", b"")
                .expect("insert");
            library.add_highlight(&highlight("h1", &id)).expect("mark");
            library.set_setting("stock", "night").expect("set");
            // Put the file back the way a version-1 library would have left it.
            library
                .conn
                .execute_batch(
                    "DROP TABLE bookmarks; DROP TABLE documents; DROP TABLE reading_log; \
                     DROP TABLE narration; DROP TABLE narration_timing; \
                     DROP TABLE narration_state; DROP TABLE secrets;",
                )
                .expect("tables drop");
            library
                .conn
                .pragma_update(None, "user_version", 1)
                .expect("version");
            id
        };

        let mut library = Library::open(&path).expect("library reopens");
        assert_eq!(library.list().expect("list").len(), 1);
        assert_eq!(library.highlights(&id).expect("marks").len(), 1);
        assert_eq!(
            library.setting("stock").expect("setting").as_deref(),
            Some("night")
        );
        assert_eq!(
            library.search("curiouser", None).expect("search").len(),
            1,
            "the index survived the migration"
        );
        let version: i32 = library
            .conn
            .query_row("PRAGMA user_version", [], |row| row.get(0))
            .expect("user_version");
        assert_eq!(version, SCHEMA_VERSION);

        library.add_bookmark(&bookmark("m1", &id)).expect("place");
        assert_eq!(library.bookmarks(&id).expect("bookmarks").len(), 1);
        library.log_reading(&id, 120).expect("log");
        assert_eq!(library.reading_log().expect("log").total_minutes, 2);
        assert!(library.document(&id).expect("document").is_none());

        // The narration tables are new in this version, and the book that was
        // in the file before they existed can be read aloud into them.
        assert_eq!(
            library.narration_status(&id).expect("status").state,
            NarrationState::None
        );
        library
            .set_audio(&id, 0, "neural:test", &tone_pcm())
            .expect("audio");
        assert!(library.audio(&id, 0).expect("audio").is_some());
        library.set_secret("openai", "sk-test").expect("key");
        assert!(library.has_secret("openai").expect("key"));

        drop(library);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn an_unknown_identifier_is_an_error_not_a_panic() {
        let mut library = Library::open_in_memory().expect("library opens");
        assert!(matches!(library.summary("nope"), Err(Error::NoSuchBook)));
        assert!(matches!(library.manifest("nope"), Err(Error::NoSuchBook)));
        assert!(matches!(
            library.chapter_html("nope", 0),
            Err(Error::NoSuchBook)
        ));
        assert!(matches!(library.cover("nope"), Err(Error::NoSuchBook)));
        assert!(matches!(
            library.set_progress(
                "nope",
                Progress {
                    chapter: 0,
                    offset: 0,
                    percent: 0.0,
                    updated_at: 0
                }
            ),
            Err(Error::NoSuchBook)
        ));
        assert!(matches!(
            library.add_highlight(&highlight("h1", "nope")),
            Err(Error::NoSuchBook)
        ));
        library.remove_highlight("nope").expect("removing nothing");

        let id = library
            .insert(&sample(), "alice.epub", b"")
            .expect("insert");
        assert!(matches!(
            library.chapter_html(&id, 99),
            Err(Error::NoSuchBook)
        ));
    }

    #[test]
    fn a_book_with_no_metadata_and_odd_text_still_stores() {
        let mut library = Library::open_in_memory().expect("library opens");
        let mut parsed = ParsedBook {
            meta: BookMeta::default(),
            format: crate::Format::Txt,
            chapters: vec![Chapter {
                id: String::new(),
                title: None,
                html: "<p>Он сказал: «да». 50° &amp; more — done.</p>".to_string(),
            }],
            toc: vec![],
            cover: None,
            resources: vec![],
        };
        let id = library.insert(&parsed, "unnamed.txt", b"").expect("insert");
        let summary = library.summary(&id).expect("summary");
        assert!(summary.title.is_empty());
        assert!(summary.authors.is_empty());
        assert!(!summary.has_cover);
        assert_eq!(summary.format, crate::Format::Txt);
        assert!(library.cover(&id).expect("cover").is_none());
        assert_eq!(
            library.manifest(&id).expect("manifest").chapter_titles,
            vec![None]
        );

        let hits = library.search("сказал", None).expect("search");
        assert_eq!(hits.len(), 1);
        assert!(hits[0].excerpt.contains(START));

        parsed.chapters[0].html.push_str("<p>more</p>");
        assert_ne!(
            library.insert(&parsed, "unnamed.txt", b"").expect("insert"),
            id
        );
    }

    #[test]
    fn a_thousand_chapters_go_in_as_one_unit() {
        let mut library = Library::open_in_memory().expect("library opens");
        let chapters: Vec<Chapter> = (0..1_000)
            .map(|i| {
                chapter(
                    &format!("c{i}"),
                    &format!("Chapter {i}"),
                    &format!("Section {i} of the record, in which little happens."),
                )
            })
            .collect();
        let id = library
            .insert(&book("A Long Book", chapters), "long.epub", b"")
            .expect("insert");
        assert_eq!(library.summary(&id).expect("summary").chapter_count, 1_000);
        assert_eq!(
            library
                .manifest(&id)
                .expect("manifest")
                .chapter_lengths
                .len(),
            1_000
        );
        assert_eq!(
            library
                .search("Section 999 of the record", None)
                .expect("search")
                .len(),
            1
        );
        assert_eq!(
            library.search("record", None).expect("search").len(),
            MAX_HITS
        );
    }

    /// A short piece of audio with the awkward values in it: full scale both
    /// ways, zero, and something negative that a byte-order mistake would
    /// mangle.
    fn tone_pcm() -> Pcm {
        Pcm {
            samples: vec![0, 1, -1, i16::MAX, i16::MIN, 4_321, -4_321],
            rate: 24_000,
        }
    }

    fn timings() -> Vec<Timing> {
        vec![
            Timing {
                start: 0,
                end: 24,
                at: 0.0,
                seconds: 1.5,
            },
            Timing {
                start: 24,
                end: 61,
                at: 1.75,
                seconds: 2.25,
            },
        ]
    }

    fn rows(library: &Library, table: &str, book_id: &str) -> i64 {
        library
            .conn
            .query_row(
                &format!("SELECT count(*) FROM {table} WHERE book_id = ?1"),
                params![book_id],
                |row| row.get(0),
            )
            .expect("count")
    }

    #[test]
    fn a_chapter_of_audio_and_its_timings_come_back_sample_for_sample() {
        let mut library = Library::open_in_memory().expect("library opens");
        let id = library
            .insert(&sample(), "alice.epub", b"")
            .expect("insert");

        assert!(library.audio(&id, 0).expect("audio").is_none());
        assert!(library.narration(&id, 0).expect("row").is_none());
        assert!(library.timings(&id, 0).expect("timings").is_empty());
        assert!(library.narration_rate(&id).expect("rate").is_none());

        let audio = tone_pcm();
        library
            .set_audio(&id, 0, "neural:irina", &audio)
            .expect("audio");
        library.set_timings(&id, 0, &timings()).expect("timings");

        let read = library
            .audio(&id, 0)
            .expect("audio")
            .expect("a rendered chapter");
        assert_eq!(read.samples, audio.samples, "little-endian, both ways");
        assert_eq!(read.rate, 24_000);

        let row = library.narration(&id, 0).expect("row").expect("a row");
        assert_eq!(row.voice, "neural:irina");
        assert_eq!(row.rate, 24_000);
        assert!((row.seconds - audio.seconds()).abs() < f64::EPSILON);
        assert!(row.rendered_at > 0);
        assert_eq!(library.narration_rate(&id).expect("rate"), Some(24_000));
        assert_eq!(library.timings(&id, 0).expect("timings"), timings());
        assert_eq!(library.narrated_chapters(&id).expect("chapters"), vec![0]);

        // A chapter read again in another voice replaces the first reading
        // rather than sitting beside it, timings and all.
        library
            .set_audio(&id, 0, "cloud:openai:alloy", &Pcm::silence(100, 16_000))
            .expect("audio");
        library.set_timings(&id, 0, &timings()[..1]).expect("cut");
        assert_eq!(
            library
                .narration(&id, 0)
                .expect("row")
                .expect("a row")
                .voice,
            "cloud:openai:alloy"
        );
        assert_eq!(library.timings(&id, 0).expect("timings").len(), 1);
        assert_eq!(rows(&library, "narration", &id), 1);
        assert_eq!(rows(&library, "narration_timing", &id), 1);

        assert!(matches!(
            library.set_audio("nope", 0, "neural:irina", &audio),
            Err(Error::NoSuchBook)
        ));
        assert!(matches!(
            library.set_timings("nope", 0, &timings()),
            Err(Error::NoSuchBook)
        ));
        assert!(library.audio("nope", 0).expect("audio").is_none());
    }

    #[test]
    fn how_far_the_narration_got_is_kept_and_cleared() {
        let mut library = Library::open_in_memory().expect("library opens");
        let id = library
            .insert(&sample(), "alice.epub", b"")
            .expect("insert");

        let fresh = library.narration_status(&id).expect("status");
        assert_eq!(fresh.state, NarrationState::None);
        assert_eq!(fresh.book_id, id);
        assert_eq!(fresh.total, 2, "the book's own chapter count");
        assert_eq!(fresh.done, 0);
        assert!(fresh.voice.is_none() && fresh.message.is_none());

        let rendering = NarrationStatus {
            book_id: id.clone(),
            state: NarrationState::Rendering,
            done: 1,
            total: 2,
            seconds: 61.5,
            voice: Some("neural:irina".to_string()),
            message: None,
        };
        library.set_narration_status(&rendering).expect("status");
        assert_eq!(library.narration_status(&id).expect("status"), rendering);

        let failed = NarrationStatus {
            state: NarrationState::Failed,
            message: Some("the voice could not be reached".to_string()),
            ..rendering.clone()
        };
        library.set_narration_status(&failed).expect("status");
        assert_eq!(library.narration_status(&id).expect("status"), failed);
        assert_eq!(
            rows(&library, "narration_state", &id),
            1,
            "one row, updated"
        );

        library
            .set_audio(&id, 0, "neural:irina", &tone_pcm())
            .expect("audio");
        library.set_timings(&id, 0, &timings()).expect("timings");
        library
            .set_audio(&id, 1, "neural:irina", &tone_pcm())
            .expect("audio");

        library.clear_narration(&id).expect("cleared");
        assert_eq!(rows(&library, "narration", &id), 0);
        assert_eq!(rows(&library, "narration_timing", &id), 0);
        assert_eq!(rows(&library, "narration_state", &id), 0);
        assert_eq!(
            library.narration_status(&id).expect("status").state,
            NarrationState::None
        );

        // One chapter at a time, for a chapter that has stopped having anything
        // to say.
        library
            .set_audio(&id, 0, "neural:irina", &tone_pcm())
            .expect("audio");
        library.set_timings(&id, 0, &timings()).expect("timings");
        library
            .set_audio(&id, 1, "neural:irina", &tone_pcm())
            .expect("audio");
        library.clear_narration_chapter(&id, 0).expect("cleared");
        assert_eq!(library.narrated_chapters(&id).expect("chapters"), vec![1]);
        assert!(library.timings(&id, 0).expect("timings").is_empty());

        assert!(matches!(
            library.narration_status("nope"),
            Err(Error::NoSuchBook)
        ));
        assert!(matches!(
            library.set_narration_status(&NarrationStatus {
                book_id: "nope".to_string(),
                ..rendering
            }),
            Err(Error::NoSuchBook)
        ));
    }

    /// A state written by a version that knows more of them than this one reads
    /// as no narration, rather than refusing to open the library.
    #[test]
    fn an_unknown_narration_state_is_no_narration() {
        let mut library = Library::open_in_memory().expect("library opens");
        let id = library
            .insert(&sample(), "alice.epub", b"")
            .expect("insert");
        library
            .set_narration_status(&NarrationStatus {
                book_id: id.clone(),
                state: NarrationState::Ready,
                done: 2,
                total: 2,
                seconds: 120.0,
                voice: Some("neural:irina".to_string()),
                message: None,
            })
            .expect("status");
        library
            .conn
            .execute("UPDATE narration_state SET state = 'mastering'", [])
            .expect("a later version wrote here");
        assert_eq!(
            library.narration_status(&id).expect("status").state,
            NarrationState::None
        );
    }

    #[test]
    fn removing_a_book_takes_its_narration_with_it() {
        let mut library = Library::open_in_memory().expect("library opens");
        let id = library
            .insert(&sample(), "alice.epub", b"")
            .expect("insert");
        library
            .set_audio(&id, 0, "neural:irina", &tone_pcm())
            .expect("audio");
        library.set_timings(&id, 0, &timings()).expect("timings");
        library
            .set_narration_status(&NarrationStatus {
                book_id: id.clone(),
                state: NarrationState::Ready,
                done: 2,
                total: 2,
                seconds: 120.0,
                voice: Some("neural:irina".to_string()),
                message: None,
            })
            .expect("status");
        library.set_secret("openai", "sk-test").expect("key");

        library.remove(&id).expect("remove");
        for table in ["narration", "narration_timing", "narration_state"] {
            assert_eq!(rows(&library, table, &id), 0, "{table} was left behind");
        }
        assert!(
            library.has_secret("openai").expect("key"),
            "a key belongs to the reader, not to a book"
        );
    }

    #[test]
    fn a_key_is_kept_by_name_and_never_handed_out_in_a_list() {
        let mut library = Library::open_in_memory().expect("library opens");
        assert!(!library.has_secret("openai").expect("key"));
        assert!(library.secret("openai").expect("key").is_none());

        library.set_secret("openai", "sk-first").expect("key");
        library.set_secret("deepl", "dl-first").expect("key");
        assert!(library.has_secret("openai").expect("key"));
        assert_eq!(
            library.secret("openai").expect("key").as_deref(),
            Some("sk-first")
        );

        library.set_secret("openai", "sk-second").expect("key");
        assert_eq!(
            library.secret("openai").expect("key").as_deref(),
            Some("sk-second"),
            "a key is replaced, not doubled"
        );

        // Nothing that goes to the interface carries a key. The settings table
        // is the only thing handed over whole, and the keys are not in it.
        assert!(library.setting("openai").expect("setting").is_none());
        library.set_setting("stock", "night").expect("set");
        let visible: Vec<String> = library
            .conn
            .prepare("SELECT key || '=' || value FROM settings")
            .expect("settings")
            .query_map([], |row| row.get(0))
            .expect("settings")
            .collect::<rusqlite::Result<Vec<_>>>()
            .expect("settings");
        assert_eq!(visible, vec!["stock=night".to_string()]);
        assert!(visible.iter().all(|row| !row.contains("sk-")));

        library.remove_secret("openai").expect("forgotten");
        assert!(!library.has_secret("openai").expect("key"));
        assert!(library.secret("openai").expect("key").is_none());
        assert!(library.has_secret("deepl").expect("key"), "one at a time");
    }

    #[test]
    fn narration_reads_the_chapter_without_its_pictures() {
        let mut library = Library::open_in_memory().expect("library opens");
        let mut parsed = sample();
        parsed.chapters[0].html = "<p>A plate.</p><img src=\"res:plate.png\" alt=\"\">".to_string();
        parsed.resources = vec![Resource {
            name: "plate.png".to_string(),
            mime: "image/png".to_string(),
            data: vec![0x89, b'P', b'N', b'G', 1, 2, 3, 4],
        }];
        let id = library.insert(&parsed, "alice.epub", b"").expect("insert");

        let source = library.chapter_source(&id, 0).expect("chapter");
        assert!(source.contains("res:plate.png"));
        assert!(
            !source.contains("data:"),
            "no image is decoded to read words"
        );
        assert!(library
            .chapter_html(&id, 0)
            .expect("chapter")
            .contains("data:image/png;base64,"));
        assert!(matches!(
            library.chapter_source(&id, 99),
            Err(Error::NoSuchBook)
        ));
    }

    #[test]
    fn a_library_file_survives_being_closed_and_reopened() {
        let dir = std::env::temp_dir().join(format!("rubric-store-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("scratch directory");
        let path = dir.join("library.sqlite");
        let _ = std::fs::remove_file(&path);

        let id = {
            let mut library = Library::open(&path).expect("library opens");
            let id = library
                .insert(&sample(), "alice.epub", b"")
                .expect("insert");
            library.set_setting("stock", "night").expect("set");
            id
        };

        let library = Library::open(&path).expect("library reopens");
        assert_eq!(library.list().expect("list").len(), 1);
        assert_eq!(
            library.setting("stock").expect("setting").as_deref(),
            Some("night")
        );
        assert_eq!(
            library
                .search("curiouser", Some(&id))
                .expect("search")
                .len(),
            1
        );
        let version: i32 = library
            .conn
            .query_row("PRAGMA user_version", [], |row| row.get(0))
            .expect("user_version");
        assert_eq!(version, SCHEMA_VERSION);

        drop(library);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
