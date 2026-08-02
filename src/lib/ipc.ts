/* The only place the interface talks to the engine.
 *
 * Under Tauri these are IPC commands into core. In a plain browser — which is
 * how the interface is developed and screenshotted on any machine — they fall
 * back to a fixture-backed mock with the same signatures. No component knows
 * which one it is talking to. */

import type {
  Bookmark,
  BookManifest,
  BookSummary,
  Catalogue,
  Highlight,
  LogSummary,
  MarkerInk,
  Progress,
  RawDocument,
  SearchHit,
  AudioExport,
  NarrationStatus,
  Settings,
  Timing,
  Translation,
  Voice,
} from "../types";

export interface Api {
  /** Every book, most recently added first. */
  libraryList(): Promise<BookSummary[]>;
  /** Fetch and add a book from a pasted address. */
  importUrl(url: string): Promise<BookSummary>;
  /** Add a book from a file on disk. */
  importPath(path: string): Promise<BookSummary>;
  /** Open the native file panel and import what is chosen. */
  importViaPanel(): Promise<BookSummary[]>;
  removeBook(id: string): Promise<void>;

  openBook(id: string): Promise<BookManifest>;
  /** Sanitised chapter HTML, `res:` references already resolved. */
  chapterHtml(id: string, index: number): Promise<string>;
  /** A displayable URL for the cover, or null if the book has none. */
  coverUrl(id: string): Promise<string | null>;

  setProgress(id: string, progress: Progress): Promise<void>;

  highlights(bookId: string): Promise<Highlight[]>;
  addHighlight(h: Omit<Highlight, "id" | "created_at">): Promise<Highlight>;
  setNote(highlightId: string, note: string | null): Promise<void>;
  removeHighlight(highlightId: string): Promise<void>;

  /** `bookId` of null searches the whole library. */
  search(query: string, bookId: string | null): Promise<SearchHit[]>;

  settings(): Promise<Settings>;
  setSettings(settings: Settings): Promise<void>;

  /** The original file, for formats Rubric shows rather than reflows: a
   * fixed-layout PDF, a CBZ. Null when the book has no stored document. */
  document(id: string): Promise<RawDocument | null>;

  bookmarks(bookId: string): Promise<Bookmark[]>;
  addBookmark(bookId: string, chapter: number, offset: number, label: string): Promise<Bookmark>;
  removeBookmark(bookmarkId: string): Promise<void>;

  /** Minutes read per day, and what they add up to. */
  readingLog(): Promise<LogSummary>;
  /** Record that reading happened, called on a timer while a book is open. */
  logReading(bookId: string, seconds: number): Promise<void>;

  /** Fetch and parse an OPDS catalogue. */
  catalogue(url: string): Promise<Catalogue>;
  /** Search within a catalogue that advertises a search address. */
  catalogueSearch(url: string, query: string): Promise<Catalogue>;

  /** Hand a word to the system dictionary. macOS shows its own panel. */
  lookUp(word: string): Promise<void>;

  /** Change the ink an existing mark is made in. */
  setInk(highlightId: string, ink: MarkerInk): Promise<void>;

  /** Translate a passage. Rejects with a plain sentence when no service is
   * configured — never with a silent empty string. */
  translate(text: string, to: string): Promise<Translation>;

  /* ---- Narration ------------------------------------------------------- */

  /** Every voice this machine can currently use, system and neural and cloud,
   * with what each needs before it will speak. */
  voices(): Promise<Voice[]>;
  /** Fetch a neural voice's model, with the reader's consent already given. */
  installVoice(voiceId: string): Promise<void>;

  /** Render a whole book to audio in the background. Returns at once; watch
   * narrationStatus. */
  narrate(bookId: string, voiceId: string): Promise<void>;
  narrationStatus(bookId: string): Promise<NarrationStatus>;
  cancelNarration(bookId: string): Promise<void>;
  /** Throw the rendered audio away. */
  clearNarration(bookId: string): Promise<void>;

  /** A URL the player can hand to an audio element, or null if this chapter
   * has not been rendered. */
  audioUrl(bookId: string, chapter: number): Promise<string | null>;
  /** Where every spoken span sits in the chapter's text. */
  timings(bookId: string, chapter: number): Promise<Timing[]>;

  /** Write the audiobook out. Returns the path it was written to. */
  exportAudiobook(bookId: string, as: AudioExport): Promise<string>;

  /** A key for a service the reader signed up to. Stored with the library,
   * never sent anywhere but the service it belongs to. */
  setSecret(name: string, value: string): Promise<void>;
  hasSecret(name: string): Promise<boolean>;
}

const isTauri = typeof window !== "undefined" && "__TAURI_INTERNALS__" in window;

async function tauriApi(): Promise<Api> {
  const { invoke } = await import("@tauri-apps/api/core");
  const { convertFileSrc } = await import("@tauri-apps/api/core");
  void convertFileSrc;
  return {
    libraryList: () => invoke("library_list"),
    importUrl: (url) => invoke("import_url", { url }),
    importPath: (path) => invoke("import_path", { path }),
    importViaPanel: async () => {
      const { open } = await import("@tauri-apps/plugin-dialog");
      const chosen = await open({
        multiple: true,
        title: "Add to the library",
        filters: [
          {
            name: "Books",
            extensions: [
              "epub", "fb2", "fb2z", "fbz", "mobi", "azw3", "azw",
              "prc", "pdf", "txt", "html", "htm", "md", "cbz",
            ],
          },
        ],
      });
      if (!chosen) return [];
      const paths = Array.isArray(chosen) ? chosen : [chosen];
      return Promise.all(paths.map((p) => invoke<BookSummary>("import_path", { path: p })));
    },
    removeBook: (id) => invoke("remove_book", { id }),
    openBook: (id) => invoke("open_book", { id }),
    chapterHtml: (id, index) => invoke("chapter_html", { id, index }),
    coverUrl: (id) => invoke("cover_data_url", { id }),
    setProgress: (id, progress) => invoke("set_progress", { id, progress }),
    highlights: (bookId) => invoke("highlights", { bookId }),
    addHighlight: (h) => invoke("add_highlight", { highlight: h }),
    setNote: (highlightId, note) => invoke("set_note", { highlightId, note }),
    removeHighlight: (highlightId) => invoke("remove_highlight", { highlightId }),
    search: (query, bookId) => invoke("search", { query, bookId }),
    settings: () => invoke("settings"),
    setSettings: (settings) => invoke("set_settings", { settings }),
    document: (id) => invoke("document", { id }),
    bookmarks: (bookId) => invoke("bookmarks", { bookId }),
    addBookmark: (bookId, chapter, offset, label) =>
      invoke("add_bookmark", { bookId, chapter, offset, label }),
    removeBookmark: (bookmarkId) => invoke("remove_bookmark", { bookmarkId }),
    readingLog: () => invoke("reading_log"),
    logReading: (bookId, seconds) => invoke("log_reading", { bookId, seconds }),
    catalogue: (url) => invoke("catalogue", { url }),
    catalogueSearch: (url, query) => invoke("catalogue_search", { url, query }),
    lookUp: (word) => invoke("look_up", { word }),
    setInk: (highlightId, ink) => invoke("set_ink", { highlightId, ink }),
    translate: (text, to) => invoke("translate", { text, to }),
    voices: () => invoke("voices"),
    installVoice: (voiceId) => invoke("install_voice", { voiceId }),
    narrate: (bookId, voiceId) => invoke("narrate", { bookId, voiceId }),
    narrationStatus: (bookId) => invoke("narration_status", { bookId }),
    cancelNarration: (bookId) => invoke("cancel_narration", { bookId }),
    clearNarration: (bookId) => invoke("clear_narration", { bookId }),
    audioUrl: (bookId, chapter) => invoke("audio_url", { bookId, chapter }),
    timings: (bookId, chapter) => invoke("timings", { bookId, chapter }),
    exportAudiobook: (bookId, as_) => invoke("export_audiobook", { bookId, as: as_ }),
    setSecret: (name, value) => invoke("set_secret", { name, value }),
    hasSecret: (name) => invoke("has_secret", { name }),
  };
}

let cached: Promise<Api> | null = null;

/** The engine. Resolves once per session. */
export function api(): Promise<Api> {
  if (!cached) {
    cached = isTauri ? tauriApi() : import("./mock").then((m) => m.mockApi());
  }
  return cached;
}
