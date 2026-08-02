//! The interface's whole vocabulary.
//!
//! Every command does the same three things: convert its arguments, hand the
//! work to rubric-core on a blocking thread, and turn an [`rubric_core::Error`]
//! into the sentence the reader is shown. Anything more than that belongs in
//! the engine.
//!
//! The command names and the argument names are the contract written down in
//! `src/lib/ipc.ts`; neither side may rename one alone.

use rubric_core::import::{self, Source};
use rubric_core::model::{Bookmark, Ink, LogSummary};
use rubric_core::opds::{self, Catalogue};
use rubric_core::store::Library;
use rubric_core::translate::{self, Translation};
use rubric_core::{BookManifest, BookSummary, Highlight, Progress, SearchHit};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, MutexGuard, PoisonError, TryLockError};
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
    pub fn library(&self) -> MutexGuard<'_, Library> {
        self.library.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The library, but only if it is free this instant. For work that must not
    /// make the window wait: remembering where the window sits while an import
    /// is still running.
    pub fn try_library(&self) -> Option<MutexGuard<'_, Library>> {
        match self.library.try_lock() {
            Ok(library) => Some(library),
            Err(TryLockError::Poisoned(poisoned)) => Some(poisoned.into_inner()),
            Err(TryLockError::WouldBlock) => None,
        }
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

/// The same, for work that touches the network instead of the library. A
/// catalogue takes as long as its server likes, and holding the library lock
/// for that would stop the reader turning a page.
async fn off_thread<T, F>(work: F) -> Result<T, String>
where
    F: FnOnce() -> rubric_core::Result<T> + Send + 'static,
    T: Send + 'static,
{
    let task = tauri::async_runtime::spawn_blocking(move || work().map_err(|e| e.to_string()));
    match task.await {
        Ok(result) => result,
        Err(_) => Err("the request stopped responding".to_string()),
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

/// The original file, for the formats Rubric shows rather than reflows: a
/// fixed-layout PDF, a comic. Mirrors `RawDocument` in src/types.ts.
///
/// The bytes cross IPC as JSON, so they go over as base64. A scan is large and
/// this is one message; it is fetched once when the book is opened, never once
/// per page.
#[derive(Debug, Clone, Serialize)]
pub struct RawDocument {
    mime: String,
    base64: String,
}

#[tauri::command]
pub async fn document(app: AppHandle, id: String) -> Result<Option<RawDocument>, String> {
    with_library(app, move |library| {
        Ok(library.document(&id)?.map(|(mime, data)| RawDocument {
            mime,
            base64: base64(&data),
        }))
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
///
/// The ink comes with it, because the reader chose it when they made the mark —
/// the block they pressed in the selection toolbar is the ink. It is the
/// reader's own choice about their own trace, so nothing here second-guesses
/// it.
#[derive(Debug, Clone, Deserialize)]
pub struct NewHighlight {
    book_id: String,
    chapter: usize,
    start: usize,
    end: usize,
    text: String,
    #[serde(default)]
    note: Option<String>,
    ink: Ink,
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
        ink: highlight.ink,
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

/// Change the ink an existing mark is made in.
///
/// Its own command rather than a field of [`set_note`], because re-inking a
/// mark and writing against it are two different things a reader does at two
/// different moments: the ink separates an argument from a fact from a doubt,
/// and that judgement often arrives after the note does.
///
/// A mark that is no longer there is the engine's answer to give, not this
/// side's to guess at.
#[tauri::command]
pub async fn set_ink(app: AppHandle, highlight_id: String, ink: Ink) -> Result<(), String> {
    with_library(app, move |library| library.set_ink(&highlight_id, ink)).await
}

#[tauri::command]
pub async fn remove_highlight(app: AppHandle, highlight_id: String) -> Result<(), String> {
    with_library(app, move |library| library.remove_highlight(&highlight_id)).await
}

#[tauri::command]
pub async fn bookmarks(app: AppHandle, book_id: String) -> Result<Vec<Bookmark>, String> {
    with_library(app, move |library| library.bookmarks(&book_id)).await
}

#[tauri::command]
pub async fn add_bookmark(
    app: AppHandle,
    book_id: String,
    chapter: usize,
    offset: usize,
    label: String,
) -> Result<Bookmark, String> {
    let placed = Bookmark {
        id: mint_id(),
        book_id,
        chapter,
        offset,
        label,
        created_at: now_secs(),
    };
    with_library(app, move |library| {
        library.add_bookmark(&placed)?;
        Ok(placed)
    })
    .await
}

#[tauri::command]
pub async fn remove_bookmark(app: AppHandle, bookmark_id: String) -> Result<(), String> {
    with_library(app, move |library| library.remove_bookmark(&bookmark_id)).await
}

#[tauri::command]
pub async fn reading_log(app: AppHandle) -> Result<LogSummary, String> {
    with_library(app, |library| library.reading_log()).await
}

#[tauri::command]
pub async fn log_reading(app: AppHandle, book_id: String, seconds: f64) -> Result<(), String> {
    let seconds = whole_seconds(seconds);
    with_library(app, move |library| library.log_reading(&book_id, seconds)).await
}

/// The interface counts in JavaScript numbers, which are not whole. One call
/// cannot be worth more than a day either: a timer that fires after the machine
/// wakes must not enter a year of reading.
fn whole_seconds(seconds: f64) -> i64 {
    if seconds.is_finite() {
        seconds.clamp(0.0, 86_400.0).round() as i64
    } else {
        0
    }
}

#[tauri::command]
pub async fn catalogue(url: String) -> Result<Catalogue, String> {
    off_thread(move || opds::browse(&url)).await
}

#[tauri::command]
pub async fn catalogue_search(url: String, query: String) -> Result<Catalogue, String> {
    off_thread(move || opds::search(&url, &query)).await
}

/// Hand a word to the system dictionary.
///
/// `dict://` is the scheme macOS registers for Dictionary.app; opening it
/// through LaunchServices is what `NSWorkspace openURL:` does, and it is the
/// route in that needs no AppKit bindings. Elsewhere there is no such service,
/// so this does nothing rather than failing.
#[tauri::command]
pub async fn look_up(word: String) -> Result<(), String> {
    let word = word.trim();
    if word.is_empty() {
        return Ok(());
    }
    let address = format!("dict://{}", percent_encoded(word));
    #[cfg(target_os = "macos")]
    tauri_plugin_opener::open_url(&address, None::<&str>).map_err(|error| error.to_string())?;
    #[cfg(not(target_os = "macos"))]
    let _ = address;
    Ok(())
}

/// Percent-encode everything but the unreserved characters, so a word with a
/// space, an apostrophe or an accent still reaches the dictionary intact.
fn percent_encoded(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for byte in text.as_bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' => {
                out.push(*byte as char);
            }
            other => {
                out.push('%');
                out.push(hex(other >> 4));
                out.push(hex(other & 0x0F));
            }
        }
    }
    out
}

fn hex(nibble: u8) -> char {
    char::from(b"0123456789ABCDEF"[nibble as usize])
}

/// What another language makes of a passage.
///
/// Two steps, and the split between them is the point. The key is read from
/// the library, which takes an instant; the service is then asked off the
/// library lock, because it answers when it likes and a reader must be able to
/// turn a page while it does. This is the same reason a catalogue is fetched
/// through [`off_thread`].
///
/// When there is no key, or the service refuses, the engine's sentence is
/// handed to the interface unchanged and shown verbatim. Nothing here invents
/// a friendlier one, and nothing here answers with an empty translation: a
/// blank half-sheet under a passage tells the reader nothing about why.
#[tauri::command]
pub async fn translate(app: AppHandle, text: String, to: String) -> Result<Translation, String> {
    let key = with_library(app, |library| library.setting(TRANSLATE_KEY)).await?;
    off_thread(move || translate::translate(&text, &to, key.as_deref())).await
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

/// Paper stocks, not "modes". Mirrors `Stock` in src/types.ts, in the same
/// order: `auto` first because it is the default, then light to dark.
#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Stock {
    Auto,
    Paper,
    Linen,
    Newsprint,
    Sepia,
    Dusk,
    Slate,
    Night,
    Ink,
}

/// Reading faces. The interface face is always Literata.
#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Face {
    Literata,
    Garamond,
    Vollkorn,
}

/// Paginated like a book, or one continuous column.
#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Flow {
    Page,
    Scroll,
}

/// Where the reader's own marks are shown.
#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum NotesPlacement {
    Margin,
    Inline,
}

/// Mirrors `Settings` in src/types.ts.
///
/// `#[serde(default)]` on the whole struct is what lets a settings row written
/// by an older version still be read: a field that did not exist then arrives
/// at its default now, and every choice the reader had already made survives.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Settings {
    stock: Stock,
    face: Face,
    size: f64,
    measure: f64,
    leading: f64,
    paragraph_space: f64,
    justified: bool,
    hyphenate: bool,
    flow: Flow,
    notes: NotesPlacement,
    click_to_turn: bool,
    hide_chrome: bool,
    speech_rate: f64,
    speech_voice: Option<String>,
    spread: bool,
    contents: bool,
    ink: Ink,
    translate_to: String,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            stock: Stock::Auto,
            face: Face::Literata,
            size: 19.0,
            measure: 66.0,
            leading: 1.63,
            paragraph_space: 0.0,
            justified: false,
            hyphenate: true,
            flow: Flow::Page,
            notes: NotesPlacement::Margin,
            click_to_turn: true,
            hide_chrome: true,
            speech_rate: 190.0,
            speech_voice: None,
            // A book open on a desk is two pages, and its contents are not a
            // secret. Both are on until the reader says otherwise.
            spread: true,
            contents: true,
            ink: Ink::Rubric,
            translate_to: "en".to_string(),
        }
    }
}

impl Settings {
    /// A stored document is only as trustworthy as the version that wrote it,
    /// so every measurement is held to the range the settings screen offers.
    fn held(self) -> Self {
        Settings {
            size: whole(self.size, 15.0, 28.0, 19.0),
            measure: whole(self.measure, 48.0, 86.0, 66.0),
            leading: fine(self.leading, 1.35, 2.0, 1.63),
            paragraph_space: snapped(self.paragraph_space),
            speech_rate: whole(self.speech_rate, 120.0, 320.0, 190.0),
            translate_to: tag(&self.translate_to),
            ..self
        }
    }
}

/// A measurement the settings screen offers in whole units.
fn whole(value: f64, low: f64, high: f64, fallback: f64) -> f64 {
    if value.is_finite() {
        value.clamp(low, high).round()
    } else {
        fallback
    }
}

/// A measurement whose fraction carries meaning — leading is 1.63, not 2 —
/// kept to two places so it comes back as the number it was set to.
fn fine(value: f64, low: f64, high: f64, fallback: f64) -> f64 {
    if value.is_finite() {
        (value.clamp(low, high) * 100.0).round() / 100.0
    } else {
        fallback
    }
}

/// The language translations are asked for, as a BCP-47 tag: letters, digits
/// and hyphens, and no longer than a tag is allowed to be. Anything else is not
/// a tag at all, so it becomes the one the interface starts with rather than a
/// request the service would only refuse.
fn tag(value: &str) -> String {
    let trimmed = value.trim();
    let plausible = !trimmed.is_empty()
        && trimmed.len() <= 35
        && trimmed
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-');
    if plausible {
        trimmed.to_string()
    } else {
        "en".to_string()
    }
}

/// Paragraph space is one of three settings, not a slider.
fn snapped(value: f64) -> f64 {
    if !value.is_finite() || value < 0.25 {
        0.0
    } else if value < 0.75 {
        0.5
    } else {
        1.0
    }
}

/// Settings live in the library file so they travel with it.
const SETTINGS_KEY: &str = "settings";

/// Where the window was when the reader last left it: the same table, its own
/// key. Read and written from [`crate`], which owns the window.
pub const WINDOW_KEY: &str = "window";

/// A key for a translation service, if the reader has put one there: the same
/// table again. It is never asked for on screen — a sheet laid over a book is
/// no place to paste a credential — and it never leaves this process except to
/// the service the engine calls.
const TRANSLATE_KEY: &str = "translate_key";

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
/// and both a cover and a document have to reach the page as text.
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

    /// A PDF crosses as `%PDF-1.4…` and the interface hands the decoded bytes
    /// straight to pdf.js, so the field names and the encoding are load-bearing.
    #[test]
    fn a_document_carries_its_mime_and_its_bytes() {
        let raw = RawDocument {
            mime: "application/pdf".to_string(),
            base64: base64(b"%PDF-1.4"),
        };
        let text = serde_json::to_string(&raw).expect("document serialise");
        assert_eq!(
            text,
            r#"{"mime":"application/pdf","base64":"JVBERi0xLjQ="}"#
        );
    }

    #[test]
    fn stored_settings_outside_the_offered_range_are_pulled_back_in() {
        let text = r#"{"stock":"ink","face":"vollkorn","size":400,"measure":0,
                       "leading":9,"paragraphSpace":7,"justified":true,"hyphenate":false,
                       "flow":"scroll","notes":"inline","clickToTurn":false,
                       "hideChrome":false,"speechRate":9000,"speechVoice":"Fiona",
                       "spread":false,"contents":false,"ink":"azure","translateTo":"  "}"#;
        let stored: Settings = serde_json::from_str(text).expect("settings parse");
        let held = stored.held();
        assert_eq!(held.size, 28.0);
        assert_eq!(held.measure, 48.0);
        assert_eq!(held.leading, 2.0);
        assert_eq!(held.paragraph_space, 1.0);
        assert_eq!(held.speech_rate, 320.0);
        assert!(matches!(held.stock, Stock::Ink));
        assert!(matches!(held.face, Face::Vollkorn));
        assert!(matches!(held.flow, Flow::Scroll));
        assert!(matches!(held.notes, NotesPlacement::Inline));
        assert_eq!(held.speech_voice.as_deref(), Some("Fiona"));
        assert!(!held.spread);
        assert!(!held.contents);
        assert!(matches!(held.ink, Ink::Azure));
        assert_eq!(held.translate_to, "en");
    }

    #[test]
    fn a_language_tag_that_is_not_one_becomes_the_one_we_started_with() {
        assert_eq!(tag("fr"), "fr");
        assert_eq!(tag("pt-BR"), "pt-BR");
        assert_eq!(tag(" ru "), "ru");
        assert_eq!(tag(""), "en");
        assert_eq!(tag("русский"), "en");
        assert_eq!(tag("fr; drop table"), "en");
        assert_eq!(tag(&"x".repeat(64)), "en");
    }

    #[test]
    fn settings_round_trip_through_the_shape_the_interface_uses() {
        let text = serde_json::to_string(&Settings::default()).expect("settings serialise");
        assert_eq!(
            text,
            r#"{"stock":"auto","face":"literata","size":19.0,"measure":66.0,"leading":1.63,"paragraphSpace":0.0,"justified":false,"hyphenate":true,"flow":"page","notes":"margin","clickToTurn":true,"hideChrome":true,"speechRate":190.0,"speechVoice":null,"spread":true,"contents":true,"ink":"rubric","translateTo":"en"}"#
        );
        let back: Settings = serde_json::from_str(&text).expect("settings parse");
        assert_eq!(back.size, 19.0);
        assert_eq!(back.measure, 66.0);
        assert_eq!(back.leading, 1.63);
    }

    /// The settings row the last version of Rubric wrote had four fields.
    /// Reading it must keep the stock and the face the reader chose.
    #[test]
    fn settings_from_an_earlier_version_keep_what_they_said() {
        let text = r#"{"stock":"night","face":"garamond","size":22,"measure":70}"#;
        let stored: Settings = serde_json::from_str(text).expect("settings parse");
        let held = stored.held();
        assert!(matches!(held.stock, Stock::Night));
        assert!(matches!(held.face, Face::Garamond));
        assert_eq!(held.size, 22.0);
        assert_eq!(held.measure, 70.0);
        assert_eq!(held.leading, 1.63);
        assert!(held.hyphenate);
        // Written before there was a spread, a contents or a second ink. The
        // reader gets this round's defaults for those and keeps the rest.
        assert!(held.spread);
        assert!(held.contents);
        assert!(matches!(held.ink, Ink::Rubric));
        assert_eq!(held.translate_to, "en");
    }

    #[test]
    fn a_measurement_that_is_not_a_number_falls_back() {
        assert_eq!(whole(f64::NAN, 15.0, 28.0, 19.0), 19.0);
        assert_eq!(whole(f64::INFINITY, 15.0, 28.0, 19.0), 19.0);
        assert_eq!(whole(18.6, 15.0, 28.0, 19.0), 19.0);
        assert_eq!(fine(f64::NAN, 1.35, 2.0, 1.63), 1.63);
        assert_eq!(fine(1.6349, 1.35, 2.0, 1.63), 1.63);
        assert_eq!(snapped(f64::NAN), 0.0);
        assert_eq!(snapped(0.4), 0.5);
        assert_eq!(snapped(-3.0), 0.0);
    }

    #[test]
    fn a_reading_timer_cannot_report_more_than_a_day() {
        assert_eq!(whole_seconds(30.4), 30);
        assert_eq!(whole_seconds(-5.0), 0);
        assert_eq!(whole_seconds(f64::NAN), 0);
        assert_eq!(whole_seconds(1e12), 86_400);
    }

    #[test]
    fn a_word_reaches_the_dictionary_whatever_is_in_it() {
        assert_eq!(percent_encoded("rubric"), "rubric");
        assert_eq!(percent_encoded("sine qua non"), "sine%20qua%20non");
        assert_eq!(percent_encoded("l'esprit"), "l%27esprit");
        assert_eq!(percent_encoded("naïve"), "na%C3%AFve");
        assert_eq!(percent_encoded("a/b?c#d"), "a%2Fb%3Fc%23d");
        assert_eq!(percent_encoded("well-read_now.~"), "well-read_now.~");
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
        let sent = r#"{"book_id":"abc","chapter":2,"start":10,"end":24,
                       "text":"curiouser","ink":"verdigris"}"#;
        let new: NewHighlight = serde_json::from_str(sent).expect("highlight parse");
        assert_eq!(new.book_id, "abc");
        assert_eq!(new.chapter, 2);
        assert_eq!(new.start, 10);
        assert_eq!(new.end, 24);
        assert!(new.note.is_none());
        assert!(matches!(new.ink, Ink::Verdigris));
    }

    /// The four inks named in `src/types.ts` are the four the engine takes.
    /// A name that did not parse would lose a mark at the moment it was made.
    #[test]
    fn every_ink_the_reader_is_offered_arrives() {
        for name in ["rubric", "ochre", "verdigris", "azure"] {
            let quoted = format!("\"{name}\"");
            assert!(
                serde_json::from_str::<Ink>(&quoted).is_ok(),
                "{name} is not an ink the engine knows"
            );
        }
    }
}
