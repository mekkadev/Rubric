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
use rubric_core::narrate::cloud::{Cloud, CLOUD_PREFIX};
use rubric_core::narrate::export::{self, AudioExport, Audiobook};
use rubric_core::narrate::neural::{Neural, NEURAL_PREFIX};
use rubric_core::narrate::score::{FootnoteSpeech, ScoreOptions, Utterance};
use rubric_core::narrate::studio::{NarrationState, NarrationStatus, Studio, Timing};
use rubric_core::narrate::voice::{Engine as Speaker, Pcm, Reported, System, Voice, SYSTEM_PREFIX};
use rubric_core::opds::{self, Catalogue};
use rubric_core::store::Library;
use rubric_core::translate::{self, Translation};
use rubric_core::{BookManifest, BookSummary, Highlight, Progress, SearchHit};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, TryLockError};
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use tauri::http::{header, Request, Response, StatusCode};
use tauri::{AppHandle, Manager, UriSchemeResponder};

/// The open library, held for the life of the process. SQLite takes one writer
/// at a time and a reader has one library, so one lock is the whole story —
/// for the work a window does, which is all measured in milliseconds.
///
/// Rendering a book aloud is not that work. It runs for hours, so it opens its
/// own connection to the same file and never takes this lock at all; that is
/// what [`Engine::path`] is here for. SQLite in WAL mode is built for exactly
/// this: readers do not block the writer and the writer does not block them.
pub struct Engine {
    library: Mutex<Library>,
    /// The library file itself, so a long piece of work can open its own
    /// connection to it.
    path: PathBuf,
    /// Where the neural voices keep their models.
    voices: PathBuf,
    /// Books being rendered, and the flag that stops each.
    running: Mutex<HashMap<String, Arc<AtomicBool>>>,
    /// The last chapter of audio served over the audio scheme, as a whole WAV
    /// file. A media element asks for one chapter in a great many byte ranges,
    /// and reading the samples back out of SQLite for every one of them would
    /// be minutes of work to answer a question already answered.
    held: Mutex<Option<Held>>,
}

/// One chapter of audio, kept for the next range request.
struct Held {
    book_id: String,
    chapter: usize,
    wav: Arc<Vec<u8>>,
}

impl Engine {
    pub fn new(library: Library, path: PathBuf, voices: PathBuf) -> Self {
        Engine {
            library: Mutex::new(library),
            path,
            voices,
            running: Mutex::new(HashMap::new()),
            held: Mutex::new(None),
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

    /// A second connection to the same library file, for work too long to hold
    /// the lock through.
    ///
    /// Opening one writes to the file — the schema is applied and the version
    /// stamped — so it can lose a race with the window's own connection. That
    /// is a moment's problem and it is treated as one: tried again, briefly,
    /// before it is called a failure.
    fn own_library(&self) -> Result<Library, String> {
        let mut last = String::new();
        for attempt in 0..ATTEMPTS {
            if attempt > 0 {
                std::thread::sleep(Duration::from_millis(100));
            }
            match Library::open(&self.path) {
                Ok(library) => return Ok(library),
                Err(error) => last = error.to_string(),
            }
        }
        Err(last)
    }

    fn running(&self) -> MutexGuard<'_, HashMap<String, Arc<AtomicBool>>> {
        self.running.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Take this book on, unless it is already being rendered. Answers the flag
    /// the run is to watch, or nothing if there is already a run watching one.
    fn take_on(&self, book_id: &str) -> Option<Arc<AtomicBool>> {
        let mut running = self.running();
        if running.contains_key(book_id) {
            return None;
        }
        let flag = Arc::new(AtomicBool::new(false));
        running.insert(book_id.to_string(), Arc::clone(&flag));
        Some(flag)
    }

    fn done_with(&self, book_id: &str) {
        self.running().remove(book_id);
    }

    /// Ask this book's run to stop at the next utterance. Nothing to do when
    /// there is no run, which is also what a second press means.
    fn stop(&self, book_id: &str) {
        if let Some(flag) = self.running().get(book_id) {
            flag.store(true, Ordering::SeqCst);
        }
    }

    fn is_rendering(&self, book_id: &str) -> bool {
        self.running().contains_key(book_id)
    }

    /// Whether any book is being rendered, which is what decides if closing the
    /// window may end the process.
    pub fn rendering(&self) -> bool {
        !self.running().is_empty()
    }

    /// One chapter as a whole WAV file, kept for the range requests that will
    /// follow it. `None` when this chapter has not been rendered.
    fn wav(&self, book_id: &str, chapter: usize) -> Option<Arc<Vec<u8>>> {
        {
            let held = self.held.lock().unwrap_or_else(PoisonError::into_inner);
            if let Some(held) = held.as_ref() {
                if held.book_id == book_id && held.chapter == chapter {
                    return Some(Arc::clone(&held.wav));
                }
            }
        }
        let audio = self.library().audio(book_id, chapter).ok().flatten()?;
        let wav = Arc::new(export::wav(&audio));
        let mut held = self.held.lock().unwrap_or_else(PoisonError::into_inner);
        *held = Some(Held {
            book_id: book_id.to_string(),
            chapter,
            wav: Arc::clone(&wav),
        });
        Some(wav)
    }

    /// Forget the chapter being held, because the audio it came from is gone.
    fn forget(&self, book_id: &str) {
        let mut held = self.held.lock().unwrap_or_else(PoisonError::into_inner);
        if held.as_ref().is_some_and(|held| held.book_id == book_id) {
            *held = None;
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

/// The same again, for work that needs more of the shell than the library: the
/// voices folder, the flag that stops a rendering, the path to the library
/// file. The sentence is made on the thread that has the error, as everywhere
/// else here.
async fn with_engine<T, F>(app: AppHandle, work: F) -> Result<T, String>
where
    F: FnOnce(&AppHandle, &Engine) -> Result<T, String> + Send + 'static,
    T: Send + 'static,
{
    let task = tauri::async_runtime::spawn_blocking(move || {
        let engine = app.state::<Engine>();
        work(&app, &engine)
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
    let key = with_library(app, |library| {
        Ok(library
            .secret(TRANSLATE_KEY)?
            .or(library.setting(TRANSLATE_KEY)?)
            .filter(|key| !key.trim().is_empty()))
    })
    .await?;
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
    /// The voice a book is narrated in. `None` means the best this machine has
    /// for the book's own language.
    voice: Option<String>,
    footnote_speech: FootnoteSpeech,
    /// The three silences, in milliseconds. They are most of the difference
    /// between a robot and a reader, so they are the reader's to set.
    pause_sentence: f64,
    pause_paragraph: f64,
    pause_section: f64,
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
            voice: None,
            footnote_speech: FootnoteSpeech::After,
            pause_sentence: 250.0,
            pause_paragraph: 600.0,
            pause_section: 1_500.0,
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
            pause_sentence: whole(self.pause_sentence, 0.0, 3_000.0, 250.0),
            pause_paragraph: whole(self.pause_paragraph, 0.0, 5_000.0, 600.0),
            pause_section: whole(self.pause_section, 0.0, 10_000.0, 1_500.0),
            ..self
        }
    }

    /// How the score is cut for this reader: the three silences and what a
    /// footnote does. Captions stay off — a caption is written to be looked at
    /// beside the plate, and read aloud it interrupts.
    fn score(&self) -> ScoreOptions {
        ScoreOptions {
            sentence: milliseconds(self.pause_sentence),
            paragraph: milliseconds(self.pause_paragraph),
            section: milliseconds(self.pause_section),
            footnotes: self.footnote_speech,
            captions: false,
        }
    }

    /// The reading speed, for the engines that can be paced.
    fn words_per_minute(&self) -> u16 {
        whole(self.speech_rate, 120.0, 320.0, 190.0) as u16
    }
}

/// A pause as a whole number of milliseconds. Already held to its range by
/// [`Settings::held`]; this is the conversion and nothing more.
fn milliseconds(value: f64) -> u32 {
    if value.is_finite() {
        value.clamp(0.0, 10_000.0).round() as u32
    } else {
        0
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

/// A key for a translation service, if the reader has put one there. It is
/// written by [`set_secret`] like every other key, read only by the engine that
/// is about to call the service, and never sent anywhere else.
const TRANSLATE_KEY: &str = "translate_key";

#[tauri::command]
pub async fn settings(app: AppHandle) -> Result<Settings, String> {
    with_library(app, |library| Ok(stored_settings(library))).await
}

/// The reader's settings as they are on disk, held to the ranges the settings
/// screen offers. A settings row that cannot be read at all is a reader who has
/// changed nothing, which is the only useful thing it can be.
fn stored_settings(library: &Library) -> Settings {
    library
        .setting(SETTINGS_KEY)
        .ok()
        .flatten()
        .and_then(|text| serde_json::from_str::<Settings>(&text).ok())
        .map(Settings::held)
        .unwrap_or_default()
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

/* ---- Narration ---------------------------------------------------------- */

/// The scheme a rendered chapter is served over.
///
/// A chapter is tens of megabytes of samples. Sending that through IPC would
/// mean base64 — a third larger again, built as one string, held twice in
/// memory, and handed to the webview as a data URL it cannot seek within. So
/// the audio is served instead: the player is given a URL, asks for the parts
/// of it it needs, and the shell answers byte ranges out of the library.
///
/// On macOS this reaches the webview as `rubric-audio://localhost/…`, which is
/// why `media-src` in the content security policy names it.
pub const AUDIO_SCHEME: &str = "rubric-audio";

/// How long a rendering is given to notice it was asked to stop, before its
/// audio is thrown away underneath it. It checks between utterances, so this is
/// one sentence of speech and a wide margin.
const STOPPING: Duration = Duration::from_millis(4_000);

/// How many times a rendering is restarted after the library refuses it.
///
/// The window and the rendering write to the same SQLite file through two
/// connections. In WAL mode they almost never collide, and when they do the
/// loser is told so immediately rather than waiting. That is a moment's
/// problem, not a book's: a rendering keeps every chapter it finished, so
/// asking again carries on from there.
const ATTEMPTS: usize = 3;

/// What a system voice is told when it is asked to render a book.
const SPOKEN_HERE: &str = "a voice from this Mac is spoken as you read, not \
    rendered to a file; choose a downloaded or a cloud voice to make an audiobook";

/// Every voice this machine can currently use.
///
/// `reported` is what `speechSynthesis` found in the webview, which is the only
/// accurate list of what macOS has installed — nothing in Rust can see it. The
/// interface may leave it out, and then the stock voices of a Mac are described
/// instead.
#[tauri::command]
pub async fn voices(app: AppHandle, reported: Option<Vec<Reported>>) -> Result<Vec<Voice>, String> {
    with_engine(app, move |_, engine| {
        let system = match &reported {
            Some(found) => System::from_shell(found),
            None => System::stock(),
        };
        let library = engine.library();
        let mut all = system.voices();
        all.extend(Neural::new(&engine.voices).voices());
        all.extend(Cloud::from_library(&library).voices());
        Ok(all)
    })
    .await
}

/// Fetch a neural voice's model. The reader has been shown the size and said
/// yes; this takes minutes and touches no part of the library.
#[tauri::command]
pub async fn install_voice(app: AppHandle, voice_id: String) -> Result<(), String> {
    let dir = with_engine(app, |_, engine| Ok(engine.voices.clone())).await?;
    let task = tauri::async_runtime::spawn_blocking(move || {
        Neural::new(dir)
            .install(&voice_id)
            .map_err(|refusal| refusal.to_string())
    });
    match task.await {
        Ok(result) => result,
        Err(_) => Err("the download stopped responding".to_string()),
    }
}

/// Render a whole book to audio in the background.
///
/// Returns as soon as the work has been taken on; everything after that is
/// watched through [`narration_status`]. The rendering runs on a thread of its
/// own with its own connection to the library, so it neither holds up the page
/// nor stops when the window is closed — closing the last window is refused as
/// a reason to exit while a book is still being read.
///
/// Asking for a book that is already being rendered is not an error. It is what
/// a second press of the same word means, and the answer to it is nothing.
#[tauri::command]
pub async fn narrate(app: AppHandle, book_id: String, voice_id: String) -> Result<(), String> {
    with_engine(app, move |app, engine| {
        begin(app, engine, book_id, voice_id)
    })
    .await
}

fn begin(app: &AppHandle, engine: &Engine, book_id: String, voice: String) -> Result<(), String> {
    if voice.trim().is_empty() {
        return Err("no voice was chosen".to_string());
    }
    if voice.starts_with(SYSTEM_PREFIX) {
        return Err(SPOKEN_HERE.to_string());
    }
    if engine.is_rendering(&book_id) {
        return Ok(());
    }

    // The reader's settings decide the score, and the score is settled before
    // the run starts: a book is rendered under the pauses it was asked for, not
    // under whatever they were changed to half way through.
    let settings = {
        let mut library = engine.library();
        let settings = stored_settings(&library);
        // A status is written now so the interface has something true to show
        // between the press and the first chapter. Whatever was already
        // rendered is kept, because this run will carry on from it.
        let mut status = library
            .narration_status(&book_id)
            .map_err(|error| error.to_string())?;
        status.state = NarrationState::Queued;
        status.voice = Some(voice.clone());
        status.message = None;
        library
            .set_narration_status(&status)
            .map_err(|error| error.to_string())?;
        settings
    };

    let Some(flag) = engine.take_on(&book_id) else {
        return Ok(());
    };
    let handle = app.clone();
    let taken = book_id.clone();
    let started = std::thread::Builder::new()
        .name("narration".to_string())
        .spawn(move || {
            let engine = handle.state::<Engine>();
            let outcome = render(&engine, &book_id, &voice, &flag, &settings);
            engine.done_with(&book_id);
            if let Err(sentence) = outcome {
                let mut library = engine.library();
                if let Ok(mut status) = library.narration_status(&book_id) {
                    status.state = NarrationState::Failed;
                    status.message = Some(sentence);
                    let _ = library.set_narration_status(&status);
                }
            }
        });
    if started.is_err() {
        engine.done_with(&taken);
        return Err("this machine would not start another thread".to_string());
    }
    Ok(())
}

/// One run, on its own connection and its own thread.
///
/// A voice that refuses is not an error here — the studio writes that into the
/// status as the sentence the voice gave, which is what the reader has to see.
/// Only the library failing underneath comes back as `Err`, and even that is
/// tried again first.
fn render(
    engine: &Engine,
    book_id: &str,
    voice: &str,
    flag: &Arc<AtomicBool>,
    settings: &Settings,
) -> Result<(), String> {
    let mut library = engine.own_library()?;
    let speaker = Voices {
        system: System::stock(),
        neural: Neural::new(&engine.voices).paced(settings.words_per_minute()),
        cloud: Cloud::from_library(&library),
    };

    let mut last = String::new();
    for attempt in 0..ATTEMPTS {
        if flag.load(Ordering::SeqCst) {
            return Ok(());
        }
        if attempt > 0 {
            std::thread::sleep(Duration::from_millis(250));
        }
        let studio = Studio::new(&speaker)
            .with_options(settings.score())
            .with_cancel(Arc::clone(flag));
        match studio.narrate(&mut library, book_id, voice) {
            Ok(_) => return Ok(()),
            Err(error) => last = error.to_string(),
        }
    }
    Err(last)
}

/// The three engines behind one list.
///
/// The reader chooses from one set of voices, so something has to send each id
/// to the engine that owns it. The prefix on the id is that something: it is
/// how the ids were made, and it is the whole of the routing.
struct Voices {
    system: System,
    neural: Neural,
    cloud: Cloud,
}

impl Speaker for Voices {
    fn voices(&self) -> Vec<Voice> {
        let mut all = self.system.voices();
        all.extend(self.neural.voices());
        all.extend(self.cloud.voices());
        all
    }

    fn speak(
        &self,
        utterance: &Utterance,
        voice: &str,
    ) -> rubric_core::narrate::voice::Result<Pcm> {
        if voice.starts_with(NEURAL_PREFIX) {
            self.neural.speak(utterance, voice)
        } else if voice.starts_with(CLOUD_PREFIX) {
            self.cloud.speak(utterance, voice)
        } else {
            self.system.speak(utterance, voice)
        }
    }
}

#[tauri::command]
pub async fn narration_status(app: AppHandle, book_id: String) -> Result<NarrationStatus, String> {
    with_library(app, move |library| library.narration_status(&book_id)).await
}

/// Stop at the next utterance. Everything already rendered stays in the
/// library, and asking again carries on from it.
#[tauri::command]
pub async fn cancel_narration(app: AppHandle, book_id: String) -> Result<(), String> {
    with_engine(app, move |_, engine| {
        engine.stop(&book_id);
        Ok(())
    })
    .await
}

/// Throw the rendered audio away.
///
/// A run in progress is stopped first and waited for, because deleting the
/// chapters out from under a rendering would only have it write more of them.
#[tauri::command]
pub async fn clear_narration(app: AppHandle, book_id: String) -> Result<(), String> {
    with_engine(app, move |_, engine| {
        engine.stop(&book_id);
        let deadline = std::time::Instant::now() + STOPPING;
        while engine.is_rendering(&book_id) && std::time::Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(50));
        }
        engine.forget(&book_id);
        engine
            .library()
            .clear_narration(&book_id)
            .map_err(|error| error.to_string())
    })
    .await
}

/// Where the player can fetch this chapter, or nothing if it has not been
/// rendered.
///
/// The address carries the moment the chapter was made, so a chapter rendered
/// again in another voice is a different address and the webview does not play
/// the one it already had.
#[tauri::command]
pub async fn audio_url(
    app: AppHandle,
    book_id: String,
    chapter: usize,
) -> Result<Option<String>, String> {
    with_library(app, move |library| {
        Ok(library.narration(&book_id, chapter)?.map(|rendered| {
            format!(
                "{AUDIO_SCHEME}://localhost/{book_id}/{chapter}.wav?rendered={}",
                rendered.rendered_at
            )
        }))
    })
    .await
}

/// Where every spoken span sits in the chapter's text.
#[tauri::command]
pub async fn timings(
    app: AppHandle,
    book_id: String,
    chapter: usize,
) -> Result<Vec<Timing>, String> {
    with_library(app, move |library| library.timings(&book_id, chapter)).await
}

/// Write the audiobook out, and answer where it was written.
///
/// Under `~/Music/Rubric`, because that is where a Mac keeps audio and a reader
/// looking for their audiobook will look there. The work runs on its own
/// connection to the library: an M4B is gigabytes of samples on the way to the
/// encoder, and the page must still turn while it is written.
#[tauri::command]
pub async fn export_audiobook(
    app: AppHandle,
    book_id: String,
    r#as: AudioExport,
) -> Result<String, String> {
    with_engine(app, move |app, engine| {
        let into = audiobooks_dir(app);
        let library = engine.own_library()?;
        let book = Audiobook::of(&library, &book_id).map_err(|error| error.to_string())?;
        if book.is_empty() {
            return Err("this book has not been read aloud yet".to_string());
        }
        let written = crate::audio::write(&library, &book, r#as, &into)?;
        Ok(written.to_string_lossy().to_string())
    })
    .await
}

/// `~/Music/Rubric`, and the reader's downloads if there is no music folder,
/// and the home directory if there is neither.
fn audiobooks_dir(app: &AppHandle) -> PathBuf {
    let paths = app.path();
    paths
        .audio_dir()
        .or_else(|_| paths.download_dir())
        .or_else(|_| paths.home_dir())
        .unwrap_or_else(|_| std::env::temp_dir())
        .join("Rubric")
}

/// A key for a service the reader signed up to.
///
/// The value is written and never read back out to the interface, never
/// printed, and never put in an error message: nothing in this function or
/// below it may say it out loud. [`has_secret`] answers whether one is set,
/// which is the only thing a settings sheet has any business knowing.
///
/// It is written twice, and that is deliberate rather than careless. The
/// library keeps secrets in a table of their own, and that is where a key
/// belongs; the voice and translation engines read their keys out of the
/// settings table by name, because that is where those engines look. Until the
/// two are one table, writing both is what makes a pasted key actually work.
///
/// An empty value forgets the key, which is how a reader stops paying for a
/// service.
#[tauri::command]
pub async fn set_secret(app: AppHandle, name: String, value: String) -> Result<(), String> {
    let name = secret_name(&name)?;
    with_library(app, move |library| {
        let value = value.trim();
        if value.is_empty() {
            library.remove_secret(&name)?;
            library.set_setting(&name, "")?;
        } else {
            library.set_secret(&name, value)?;
            library.set_setting(&name, value)?;
        }
        Ok(())
    })
    .await
}

#[tauri::command]
pub async fn has_secret(app: AppHandle, name: String) -> Result<bool, String> {
    let name = secret_name(&name)?;
    with_library(app, move |library| {
        Ok(library.has_secret(&name)?
            || library
                .setting(&name)?
                .is_some_and(|value| !value.trim().is_empty()))
    })
    .await
}

/// The names a key may be kept under: what the engines already use, and nothing
/// that could be mistaken for something else in the same table.
fn secret_name(name: &str) -> Result<String, String> {
    let trimmed = name.trim();
    let plausible = !trimmed.is_empty()
        && trimmed.len() <= 64
        && trimmed
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '.' || c == '_' || c == '-');
    if plausible {
        Ok(trimmed.to_string())
    } else {
        Err("that is not a name a key can be kept under".to_string())
    }
}

/* ---- Serving the audio -------------------------------------------------- */

/// Answer one request on the audio scheme.
///
/// Off the thread that draws the page: a chapter is read out of SQLite and
/// wrapped as a WAV the first time it is asked for, and a media element asks
/// the first time in the middle of a page turn.
pub fn serve_audio(app: &AppHandle, request: Request<Vec<u8>>, responder: UriSchemeResponder) {
    let app = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        responder.respond(answer(&app, &request));
    });
}

fn answer(app: &AppHandle, request: &Request<Vec<u8>>) -> Response<Vec<u8>> {
    let Some((book_id, chapter)) = addressed(request.uri().path()) else {
        return refused(StatusCode::NOT_FOUND);
    };
    let Some(engine) = app.try_state::<Engine>() else {
        return refused(StatusCode::NOT_FOUND);
    };
    let Some(wav) = engine.wav(&book_id, chapter) else {
        return refused(StatusCode::NOT_FOUND);
    };
    let total = wav.len() as u64;
    let asked = request
        .headers()
        .get(header::RANGE)
        .and_then(|value| value.to_str().ok())
        .and_then(|text| wanted(text, total));

    let (status, from, to) = match asked {
        Some((from, to)) => (StatusCode::PARTIAL_CONTENT, from, to),
        None if total == 0 => (StatusCode::OK, 0, 0),
        None => (StatusCode::OK, 0, total - 1),
    };
    let body = wav
        .get(from as usize..(to + 1).min(total) as usize)
        .unwrap_or_default()
        .to_vec();

    let mut built = Response::builder()
        .status(status)
        .header(header::CONTENT_TYPE, "audio/wav")
        .header(header::ACCEPT_RANGES, "bytes")
        .header(header::CONTENT_LENGTH, body.len().to_string())
        // The audio belongs to the reader and to this window. Nothing else may
        // ask for it, so nothing else is told it may.
        .header(header::CACHE_CONTROL, "no-store");
    if status == StatusCode::PARTIAL_CONTENT {
        built = built.header(header::CONTENT_RANGE, format!("bytes {from}-{to}/{total}"));
    }
    built
        .body(body)
        .unwrap_or_else(|_| refused(StatusCode::NOT_FOUND))
}

fn refused(status: StatusCode) -> Response<Vec<u8>> {
    let mut response = Response::new(Vec::new());
    *response.status_mut() = status;
    response
}

/// Which chapter of which book a path addresses: `/<book>/<chapter>.wav`.
///
/// Nothing else is served. A book identifier in this library is hexadecimal and
/// a chapter is a number, so anything else is refused before it reaches the
/// library, and no path can be bent into meaning a file.
fn addressed(path: &str) -> Option<(String, usize)> {
    let (book_id, chapter) = path.trim_start_matches('/').split_once('/')?;
    if book_id.is_empty() || book_id.len() > 64 || !book_id.chars().all(|c| c.is_ascii_hexdigit()) {
        return None;
    }
    let chapter = chapter.strip_suffix(".wav")?.parse().ok()?;
    Some((book_id.to_string(), chapter))
}

/// The byte range a player asked for, held to what there is.
///
/// One range only: a media element asks for one, and answering several would
/// mean a multipart body for no gain. Anything unreadable is treated as no
/// range at all, and the whole chapter is sent.
fn wanted(asked: &str, total: u64) -> Option<(u64, u64)> {
    if total == 0 {
        return None;
    }
    let spec = asked.trim().strip_prefix("bytes=")?;
    if spec.contains(',') {
        return None;
    }
    let (first, last) = spec.split_once('-')?;
    let (from, to) = match (first.trim(), last.trim()) {
        // `bytes=-500`: the last five hundred bytes.
        ("", tail) => {
            let tail: u64 = tail.parse().ok()?;
            if tail == 0 {
                return None;
            }
            (total.saturating_sub(tail), total - 1)
        }
        (head, "") => (head.parse().ok()?, total - 1),
        (head, tail) => (head.parse().ok()?, tail.parse::<u64>().ok()?.min(total - 1)),
    };
    (from <= to && from < total).then_some((from, to))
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
                       "spread":false,"contents":false,"ink":"azure","translateTo":"  ",
                       "voice":"neural:ru_RU-irina-medium","footnoteSpeech":"inline",
                       "pauseSentence":-40,"pauseParagraph":90000,"pauseSection":1200.4}"#;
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
        assert_eq!(held.voice.as_deref(), Some("neural:ru_RU-irina-medium"));
        assert_eq!(held.pause_sentence, 0.0);
        assert_eq!(held.pause_paragraph, 5_000.0);
        assert_eq!(held.pause_section, 1_200.0);
        assert_eq!(
            held.score(),
            ScoreOptions {
                sentence: 0,
                paragraph: 5_000,
                section: 1_200,
                footnotes: FootnoteSpeech::Inline,
                captions: false,
            }
        );
        assert_eq!(held.words_per_minute(), 320);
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
            r#"{"stock":"auto","face":"literata","size":19.0,"measure":66.0,"leading":1.63,"paragraphSpace":0.0,"justified":false,"hyphenate":true,"flow":"page","notes":"margin","clickToTurn":true,"hideChrome":true,"speechRate":190.0,"speechVoice":null,"spread":true,"contents":true,"ink":"rubric","translateTo":"en","voice":null,"footnoteSpeech":"after","pauseSentence":250.0,"pauseParagraph":600.0,"pauseSection":1500.0}"#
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
        // Written before there was a narration at all: the three silences are
        // this round's defaults, which are the ones `src/types.ts` declares.
        assert!(held.voice.is_none());
        assert_eq!(held.pause_sentence, 250.0);
        assert_eq!(held.pause_paragraph, 600.0);
        assert_eq!(held.pause_section, 1_500.0);
        assert!(matches!(held.footnote_speech, FootnoteSpeech::After));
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

    #[test]
    fn an_audio_address_names_one_chapter_of_one_book_and_nothing_else() {
        assert_eq!(
            addressed("/9f86d081884c7d65/12.wav"),
            Some(("9f86d081884c7d65".to_string(), 12))
        );
        assert_eq!(addressed("/abc/0.wav"), Some(("abc".to_string(), 0)));

        // Nothing that is not a chapter of a book in this library.
        assert_eq!(addressed("/abc/0.mp3"), None);
        assert_eq!(addressed("/abc/one.wav"), None);
        assert_eq!(addressed("/abc/-1.wav"), None);
        assert_eq!(addressed("/abc"), None);
        assert_eq!(addressed("/"), None);
        assert_eq!(addressed(""), None);
        assert_eq!(addressed("//0.wav"), None);
        // An identifier is sixteen hex characters, so a path cannot be bent
        // into meaning a file.
        assert_eq!(addressed("/../../etc/passwd/0.wav"), None);
        assert_eq!(addressed("/library.sqlite/0.wav"), None);
        assert_eq!(addressed(&format!("/{}/0.wav", "a".repeat(65))), None);
    }

    #[test]
    fn a_range_is_read_the_way_a_player_writes_it() {
        assert_eq!(wanted("bytes=0-99", 1_000), Some((0, 99)));
        assert_eq!(wanted("bytes=44-", 1_000), Some((44, 999)));
        assert_eq!(wanted("bytes=-100", 1_000), Some((900, 999)));
        assert_eq!(wanted(" bytes=0-4000 ", 1_000), Some((0, 999)));
        assert_eq!(wanted("bytes=-4000", 1_000), Some((0, 999)));
        assert_eq!(wanted("bytes=0-0", 1_000), Some((0, 0)));

        // Anything unreadable, out of the file, or asking for several ranges is
        // treated as no range at all, and the whole chapter is sent.
        assert_eq!(wanted("bytes=1000-1200", 1_000), None);
        assert_eq!(wanted("bytes=500-400", 1_000), None);
        assert_eq!(wanted("bytes=-0", 1_000), None);
        assert_eq!(wanted("bytes=0-99,200-299", 1_000), None);
        assert_eq!(wanted("items=0-99", 1_000), None);
        assert_eq!(wanted("bytes=abc-def", 1_000), None);
        assert_eq!(wanted("bytes=0-99", 0), None);
    }

    /// The address carries the moment the chapter was rendered, so a chapter
    /// read again in another voice is not the one the webview already has.
    #[test]
    fn an_audio_address_is_the_one_the_scheme_answers() {
        let address = format!("{AUDIO_SCHEME}://localhost/abc/3.wav?rendered=1717171717");
        assert!(address.starts_with("rubric-audio://"));
        let path = address
            .trim_start_matches("rubric-audio://localhost")
            .split('?')
            .next()
            .expect("a path");
        assert_eq!(addressed(path), Some(("abc".to_string(), 3)));
    }

    #[test]
    fn a_key_is_kept_under_a_name_the_engines_already_use() {
        let kept = |name: &str| secret_name(name).ok();
        assert_eq!(
            kept("voice.openai.key").as_deref(),
            Some("voice.openai.key")
        );
        assert_eq!(kept(" translate_key ").as_deref(), Some("translate_key"));
        assert_eq!(
            kept("voice.azure.region").as_deref(),
            Some("voice.azure.region")
        );
        assert!(secret_name("").is_err());
        assert!(secret_name("   ").is_err());
        assert!(secret_name("key; drop table secrets").is_err());
        assert!(secret_name("ключ").is_err());
        assert!(secret_name(&"k".repeat(65)).is_err());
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
