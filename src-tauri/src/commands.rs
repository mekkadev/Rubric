//! The interface's whole vocabulary.
//!
//! Every command does the same three things: convert its arguments, hand the
//! work to rubric-core on a blocking thread, and turn an [`rubric_core::Error`]
//! into the sentence the reader is shown. Anything more than that belongs in
//! the engine.

use rubric_core::import::{self, Source};
use rubric_core::store::Library;
use rubric_core::{BookManifest, BookSummary, Highlight, Progress, SearchHit};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::{SystemTime, UNIX_EPOCH};
use tauri::{AppHandle, Manager};

/// The open library, held for the life of the process. SQLite takes one writer
/// at a time and a reader has one library, so one lock is the whole story.
pub struct Engine {
    library: Mutex<Library>,
}

impl Engine {
    pub fn new(library: Library) -> Self {
        Engine {
            library: Mutex::new(library),
        }
    }

    /// A command that panicked mid-transaction poisons the lock. SQLite has
    /// already rolled that transaction back, so the file is still sound and
    /// refusing to open it again would only strand the reader.
    fn library(&self) -> MutexGuard<'_, Library> {
        self.library.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// Run `work` against the library on a blocking thread.
///
/// Parsing a book and fetching one both take seconds; neither may sit on the
/// thread that draws the page.
async fn with_library<T, F>(app: AppHandle, work: F) -> Result<T, String>
where
    F: FnOnce(&mut Library) -> rubric_core::Result<T> + Send + 'static,
    T: Send + 'static,
{
    let task = tauri::async_runtime::spawn_blocking(move || {
        let engine = app.state::<Engine>();
        let mut library = engine.library();
        work(&mut library).map_err(|error| error.to_string())
    });
    match task.await {
        Ok(result) => result,
        Err(_) => Err("the library stopped responding".to_string()),
    }
}

#[tauri::command]
pub async fn library_list(app: AppHandle) -> Result<Vec<BookSummary>, String> {
    with_library(app, |library| library.list()).await
}

#[tauri::command]
pub async fn import_url(app: AppHandle, url: String) -> Result<BookSummary, String> {
    with_library(app, move |library| {
        import::import(library, Source::Url(url))
    })
    .await
}

#[tauri::command]
pub async fn import_path(app: AppHandle, path: String) -> Result<BookSummary, String> {
    with_library(app, move |library| {
        import::import(library, Source::Path(PathBuf::from(path)))
    })
    .await
}

#[tauri::command]
pub async fn remove_book(app: AppHandle, id: String) -> Result<(), String> {
    with_library(app, move |library| library.remove(&id)).await
}

#[tauri::command]
pub async fn open_book(app: AppHandle, id: String) -> Result<BookManifest, String> {
    with_library(app, move |library| library.manifest(&id)).await
}

#[tauri::command]
pub async fn chapter_html(app: AppHandle, id: String, index: usize) -> Result<String, String> {
    with_library(app, move |library| library.chapter_html(&id, index)).await
}

#[tauri::command]
pub async fn cover_data_url(app: AppHandle, id: String) -> Result<Option<String>, String> {
    with_library(app, move |library| {
        Ok(library
            .cover(&id)?
            .map(|(mime, data)| format!("data:{mime};base64,{}", base64(&data))))
    })
    .await
}

#[tauri::command]
pub async fn set_progress(app: AppHandle, id: String, progress: Progress) -> Result<(), String> {
    with_library(app, move |library| library.set_progress(&id, progress)).await
}

#[tauri::command]
pub async fn highlights(app: AppHandle, book_id: String) -> Result<Vec<Highlight>, String> {
    with_library(app, move |library| library.highlights(&book_id)).await
}

/// A mark as the interface hands it over: everything but the two fields only
/// this side can fill in.
#[derive(Debug, Clone, Deserialize)]
pub struct NewHighlight {
    book_id: String,
    chapter: usize,
    start: usize,
    end: usize,
    text: String,
    #[serde(default)]
    note: Option<String>,
}

#[tauri::command]
pub async fn add_highlight(app: AppHandle, highlight: NewHighlight) -> Result<Highlight, String> {
    let mark = Highlight {
        id: mint_id(),
        book_id: highlight.book_id,
        chapter: highlight.chapter,
        start: highlight.start,
        end: highlight.end,
        text: highlight.text,
        note: highlight.note,
        created_at: now_secs(),
    };
    with_library(app, move |library| {
        library.add_highlight(&mark)?;
        Ok(mark)
    })
    .await
}

#[tauri::command]
pub async fn set_note(
    app: AppHandle,
    highlight_id: String,
    note: Option<String>,
) -> Result<(), String> {
    with_library(app, move |library| {
        library.set_note(&highlight_id, note.as_deref())
    })
    .await
}

#[tauri::command]
pub async fn remove_highlight(app: AppHandle, highlight_id: String) -> Result<(), String> {
    with_library(app, move |library| library.remove_highlight(&highlight_id)).await
}

#[tauri::command]
pub async fn search(
    app: AppHandle,
    query: String,
    book_id: Option<String>,
) -> Result<Vec<SearchHit>, String> {
    with_library(app, move |library| {
        library.search(&query, book_id.as_deref())
    })
    .await
}

/// Paper stocks, not "modes". Mirrors `Stock` in src/types.ts.
#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Stock {
    Paper,
    Dusk,
    Night,
}

/// Reading faces. The interface face is always Literata.
#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Face {
    Literata,
    Garamond,
    Vollkorn,
}

/// Mirrors `Settings` in src/types.ts.
#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub struct Settings {
    stock: Stock,
    face: Face,
    size: f64,
    measure: f64,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            stock: Stock::Paper,
            face: Face::Literata,
            size: 19.0,
            measure: 66.0,
        }
    }
}

impl Settings {
    /// A stored document is only as trustworthy as the version that wrote it,
    /// so the two measurements are held to the range the interface offers.
    fn held(self) -> Self {
        Settings {
            size: held(self.size, 16.0, 24.0, 19.0),
            measure: held(self.measure, 54.0, 78.0, 66.0),
            ..self
        }
    }
}

fn held(value: f64, low: f64, high: f64, fallback: f64) -> f64 {
    if value.is_finite() {
        value.clamp(low, high).round()
    } else {
        fallback
    }
}

/// Settings live in the library file so they travel with it.
const SETTINGS_KEY: &str = "settings";

#[tauri::command]
pub async fn settings(app: AppHandle) -> Result<Settings, String> {
    with_library(app, |library| {
        Ok(library
            .setting(SETTINGS_KEY)?
            .and_then(|text| serde_json::from_str::<Settings>(&text).ok())
            .map(Settings::held)
            .unwrap_or_default())
    })
    .await
}

#[tauri::command]
pub async fn set_settings(app: AppHandle, settings: Settings) -> Result<(), String> {
    with_library(app, move |library| {
        if let Ok(text) = serde_json::to_string(&settings.held()) {
            library.set_setting(SETTINGS_KEY, &text)?;
        }
        Ok(())
    })
    .await
}

/// Marks are identified here because the model carries an id and the engine
/// does not invent one: the clock, plus a counter for marks made within the
/// same nanosecond.
fn mint_id() -> String {
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|since| since.as_nanos() as u64)
        .unwrap_or_default();
    let count = COUNTER.fetch_add(1, Ordering::Relaxed) & 0xFFFF;
    format!("{nanos:016x}{count:04x}")
}

fn now_secs() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|since| since.as_secs() as i64)
        .unwrap_or_default()
}

/// Standard base64, written out because the shell carries no base64 dependency
/// and a cover has to reach the page as a data URI.
fn base64(bytes: &[u8]) -> String {
    const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let word = (chunk[0] as u32) << 16
            | (*chunk.get(1).unwrap_or(&0) as u32) << 8
            | *chunk.get(2).unwrap_or(&0) as u32;
        let digit = |shift: u32| ALPHABET[(word >> shift) as usize & 0x3F] as char;
        out.push(digit(18));
        out.push(digit(12));
        out.push(if chunk.len() > 1 { digit(6) } else { '=' });
        out.push(if chunk.len() > 2 { digit(0) } else { '=' });
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn base64_pads_every_tail_length() {
        assert_eq!(base64(b""), "");
        assert_eq!(base64(b"f"), "Zg==");
        assert_eq!(base64(b"fo"), "Zm8=");
        assert_eq!(base64(b"foo"), "Zm9v");
        assert_eq!(base64(b"foob"), "Zm9vYg==");
        assert_eq!(base64(b"fooba"), "Zm9vYmE=");
        assert_eq!(base64(b"foobar"), "Zm9vYmFy");
        assert_eq!(base64(&[0x89, b'P', b'N', b'G']), "iVBORw==");
        assert_eq!(base64(&[0xFF, 0xFF, 0xFF]), "////");
        assert_eq!(base64(&[0xFB, 0xF0]), "+/A=");
    }

    #[test]
    fn a_cover_of_any_length_encodes_to_a_multiple_of_four() {
        for length in 0..64usize {
            let bytes: Vec<u8> = (0..length).map(|i| (i * 7 % 251) as u8).collect();
            let encoded = base64(&bytes);
            assert_eq!(encoded.len() % 4, 0, "{length} bytes");
            assert_eq!(encoded.len(), length.div_ceil(3) * 4);
        }
    }

    #[test]
    fn stored_settings_outside_the_offered_range_are_pulled_back_in() {
        let text = r#"{"stock":"night","face":"vollkorn","size":400,"measure":0}"#;
        let stored: Settings = serde_json::from_str(text).expect("settings parse");
        let held = stored.held();
        assert_eq!(held.size, 24.0);
        assert_eq!(held.measure, 54.0);
        assert!(matches!(held.stock, Stock::Night));
        assert!(matches!(held.face, Face::Vollkorn));
    }

    #[test]
    fn settings_round_trip_through_the_shape_the_interface_uses() {
        let text = serde_json::to_string(&Settings::default()).expect("settings serialise");
        assert_eq!(
            text,
            r#"{"stock":"paper","face":"literata","size":19.0,"measure":66.0}"#
        );
        let back: Settings = serde_json::from_str(&text).expect("settings parse");
        assert_eq!(back.size, 19.0);
        assert_eq!(back.measure, 66.0);
    }

    #[test]
    fn a_measurement_that_is_not_a_number_falls_back() {
        assert_eq!(held(f64::NAN, 16.0, 24.0, 19.0), 19.0);
        assert_eq!(held(f64::INFINITY, 16.0, 24.0, 19.0), 19.0);
        assert_eq!(held(18.6, 16.0, 24.0, 19.0), 19.0);
    }

    #[test]
    fn minted_identifiers_do_not_repeat() {
        let mut seen = std::collections::HashSet::new();
        for _ in 0..1_000 {
            assert!(seen.insert(mint_id()), "an identifier repeated");
        }
        assert!(seen.iter().all(|id| id.len() == 20));
    }

    #[test]
    fn a_mark_from_the_interface_has_the_fields_the_model_wants() {
        let sent = r#"{"book_id":"abc","chapter":2,"start":10,"end":24,"text":"curiouser"}"#;
        let new: NewHighlight = serde_json::from_str(sent).expect("highlight parse");
        assert_eq!(new.book_id, "abc");
        assert_eq!(new.chapter, 2);
        assert_eq!(new.start, 10);
        assert_eq!(new.end, 24);
        assert!(new.note.is_none());
    }
}
