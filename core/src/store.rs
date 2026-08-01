//! The library: one SQLite file holding every book, mark and position.
//!
//! Single-file storage on purpose. A reader's library should be one object they
//! can copy to another machine, back up, or delete — not a directory of opaque
//! caches.

use crate::model::{
    BookManifest, BookMeta, BookSummary, Format, Highlight, ParsedBook, Progress, SearchHit,
    TocEntry,
};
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

const SCHEMA_VERSION: i32 = 1;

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
        conn.pragma_update(None, "user_version", SCHEMA_VERSION)?;
        Ok(Library { conn })
    }

    /// Store a parsed book and return its identifier. Idempotent: storing
    /// content already present returns the existing id and changes nothing,
    /// preserving the reader's progress and marks.
    pub fn insert(&mut self, book: &ParsedBook, source: &str) -> Result<String> {
        let texts: Vec<String> = book.chapters.iter().map(|c| text_of(&c.html)).collect();
        let id = content_id(&book.meta.title, &book.meta.authors, &texts);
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
        }
        tx.commit()?;
        Ok(id)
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
                 created_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8) \
                 ON CONFLICT(id) DO UPDATE SET chapter = excluded.chapter, \
                 \"start\" = excluded.\"start\", \"end\" = excluded.\"end\", \
                 text = excluded.text, note = excluded.note",
            )?
            .execute(params![
                highlight.id,
                highlight.book_id,
                highlight.chapter as i64,
                highlight.start as i64,
                highlight.end as i64,
                highlight.text,
                highlight.note,
                highlight.created_at
            ])?;
        Ok(())
    }

    pub fn highlights(&self, book_id: &str) -> Result<Vec<Highlight>> {
        let mut stmt = self.conn.prepare_cached(
            "SELECT id, book_id, chapter, \"start\", \"end\", text, note, created_at \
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
                created_at: row.get(7)?,
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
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
fn content_id(title: &str, authors: &[String], texts: &[String]) -> String {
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
            created_at: 1_700_000_000,
        }
    }

    #[test]
    fn a_book_comes_back_as_it_went_in() {
        let mut library = Library::open_in_memory().expect("library opens");
        let parsed = sample();
        let id = library.insert(&parsed, "alice.epub").expect("insert");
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
        let first = library.insert(&sample(), "alice.epub").expect("insert");
        let second = library
            .insert(
                &book(
                    "Sylvie and Bruno",
                    vec![chapter("c1", "One", "A long tale.")],
                ),
                "sylvie.epub",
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
        let id = library.insert(&sample(), "alice.epub").expect("insert");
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
            .insert(&sample(), "a-different-name.epub")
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
        let plain = library.insert(&sample(), "alice.epub").expect("insert");

        let mut restyled = sample();
        for chapter in &mut restyled.chapters {
            chapter.html = chapter.html.replace("<p>", "<p id=\"x\"><em></em>");
        }
        assert_eq!(
            library.insert(&restyled, "alice.fb2").expect("insert"),
            plain,
            "markup differences are not a different book"
        );

        let mut retitled = sample();
        retitled.meta.title = "Alice in Wonderland".to_string();
        assert_ne!(
            library.insert(&retitled, "other.epub").expect("insert"),
            plain
        );
    }

    #[test]
    fn progress_round_trips_and_replaces() {
        let mut library = Library::open_in_memory().expect("library opens");
        let id = library.insert(&sample(), "alice.epub").expect("insert");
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
        let id = library.insert(&sample(), "alice.epub").expect("insert");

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
    fn search_marks_the_match_in_the_excerpt() {
        let mut library = Library::open_in_memory().expect("library opens");
        let id = library.insert(&sample(), "alice.epub").expect("insert");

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
        let alice = library.insert(&sample(), "alice.epub").expect("insert");
        let other = library
            .insert(
                &book(
                    "A Tangled Tale",
                    vec![chapter("c1", "Knot I", "Alice is not in this book at all.")],
                ),
                "tangled.epub",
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
        library.insert(&sample(), "alice.epub").expect("insert");
        assert!(library
            .search("nothing to do Curiouser", None)
            .expect("search")
            .is_empty());
    }

    #[test]
    fn removing_a_book_takes_everything_with_it() {
        let mut library = Library::open_in_memory().expect("library opens");
        let id = library.insert(&sample(), "alice.epub").expect("insert");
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

        library.remove(&id).expect("remove");
        assert!(library.list().expect("list").is_empty());
        assert!(matches!(library.summary(&id), Err(Error::NoSuchBook)));
        assert!(library.highlights(&id).expect("marks").is_empty());
        assert!(library
            .search("curiouser", None)
            .expect("search")
            .is_empty());
        assert!(matches!(library.remove(&id), Err(Error::NoSuchBook)));

        let counts: [i64; 4] = ["chapters", "resources", "progress", "search_map"].map(|table| {
            library
                .conn
                .query_row(&format!("SELECT count(*) FROM {table}"), [], |row| {
                    row.get(0)
                })
                .unwrap_or(-1)
        });
        assert_eq!(counts, [0, 0, 0, 0]);

        let again = library.insert(&sample(), "alice.epub").expect("reinsert");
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
        let id = library.insert(&parsed, "alice.epub").expect("insert");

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

        let id = library.insert(&sample(), "alice.epub").expect("insert");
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
        let id = library.insert(&parsed, "unnamed.txt").expect("insert");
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
        assert_ne!(library.insert(&parsed, "unnamed.txt").expect("insert"), id);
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
            .insert(&book("A Long Book", chapters), "long.epub")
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

    #[test]
    fn a_library_file_survives_being_closed_and_reopened() {
        let dir = std::env::temp_dir().join(format!("rubric-store-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("scratch directory");
        let path = dir.join("library.sqlite");
        let _ = std::fs::remove_file(&path);

        let id = {
            let mut library = Library::open(&path).expect("library opens");
            let id = library.insert(&sample(), "alice.epub").expect("insert");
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
