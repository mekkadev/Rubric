/* Mirrors core/src/model.rs exactly. When one changes, the other changes in
 * the same commit — there is no code generation step to hide behind. */

export type Format =
  | "epub"
  | "fb2"
  | "mobi"
  | "azw3"
  | "pdf"
  | "txt"
  | "html"
  | "markdown"
  | "cbz"
  | "unknown";

export interface BookMeta {
  title: string;
  authors: string[];
  language: string | null;
  publisher: string | null;
  description: string | null;
  published: string | null;
  identifier: string | null;
}

export interface TocEntry {
  title: string;
  chapter: number;
  anchor: string | null;
  children: TocEntry[];
}

export interface Progress {
  chapter: number;
  offset: number;
  /** Of the whole book, 0–1. */
  percent: number;
  updated_at: number;
}

export interface BookSummary {
  id: string;
  title: string;
  authors: string[];
  format: Format;
  language: string | null;
  chapter_count: number;
  char_count: number;
  added_at: number;
  source: string;
  has_cover: boolean;
  progress: Progress | null;
}

export interface BookManifest {
  id: string;
  meta: BookMeta;
  format: Format;
  toc: TocEntry[];
  chapter_lengths: number[];
  chapter_titles: (string | null)[];
  progress: Progress | null;
}

/** The inks a reader may mark in. A scribe kept more than one; see DESIGN §3.
 * The interface never uses any of them for itself. */
export type MarkerInk = "rubric" | "ochre" | "verdigris" | "azure";

export const INKS: readonly { key: MarkerInk; name: string }[] = [
  { key: "rubric", name: "Vermilion" },
  { key: "ochre", name: "Ochre" },
  { key: "verdigris", name: "Verdigris" },
  { key: "azure", name: "Azure" },
];

export interface Highlight {
  id: string;
  book_id: string;
  chapter: number;
  start: number;
  end: number;
  text: string;
  note: string | null;
  ink: MarkerInk;
  created_at: number;
}

export interface SearchHit {
  book_id: string;
  book_title: string;
  chapter: number;
  chapter_title: string | null;
  /** Match delimited by  and . */
  excerpt: string;
}

/** Paper stocks, not "themes". `auto` follows the system appearance, which is
 * what a Mac application is expected to do and therefore the default.
 *
 * Every stock is a real paper: a ground, an ink, and one vermilion that belongs
 * to the reader's marks. They are ordered light to dark, which is the order the
 * settings page shows them in. */
export type Stock =
  | "auto"
  | "paper"
  | "linen"
  | "newsprint"
  | "sepia"
  | "dusk"
  | "slate"
  | "night"
  | "ink";

/** What `auto` resolves to. Only these reach the document element. */
export type ResolvedStock = Exclude<Stock, "auto">;

export const STOCKS: readonly { key: Stock; name: string; note: string }[] = [
  { key: "auto", name: "Automatic", note: "follows the system" },
  { key: "paper", name: "Paper", note: "warm white" },
  { key: "linen", name: "Linen", note: "warmer, softer" },
  { key: "newsprint", name: "Newsprint", note: "cool grey" },
  { key: "sepia", name: "Sepia", note: "aged, low glare" },
  { key: "dusk", name: "Dusk", note: "for late afternoon" },
  { key: "slate", name: "Slate", note: "dark, cool" },
  { key: "night", name: "Night", note: "dark, warm" },
  { key: "ink", name: "Ink", note: "black, highest contrast" },
];

/** The languages the interface speaks. Not the languages of books, which are
 * whatever the books are. */
export type Lang = "en" | "de" | "ru";

export const LANGS: readonly { key: Lang; name: string; endonym: string }[] = [
  { key: "en", name: "English", endonym: "English" },
  { key: "de", name: "German", endonym: "Deutsch" },
  { key: "ru", name: "Russian", endonym: "Русский" },
];

/** Reading faces the reader may choose. The interface stays Literata. */
export type Face = "literata" | "garamond" | "vollkorn";

export const FACES: readonly { key: Face; name: string; note: string }[] = [
  { key: "literata", name: "Literata", note: "drawn for screens" },
  { key: "garamond", name: "EB Garamond", note: "old-style, quiet" },
  { key: "vollkorn", name: "Vollkorn", note: "sturdier, warmer" },
];

/** Paginated like a book, or one continuous column. */
export type Flow = "page" | "scroll";

/** Where the reader's own marks are shown. */
export type NotesPlacement = "margin" | "inline";

export interface Settings {
  stock: Stock;
  face: Face;
  /** Body size in px, 15–28. */
  size: number;
  /** Measure in characters, 48–86. */
  measure: number;
  /** Leading as a multiple of the size, 1.35–2.0. */
  leading: number;
  /** Extra space between paragraphs, in baselines: 0, 0.5 or 1. */
  paragraphSpace: number;
  /** Justify the text column rather than setting it ragged right. */
  justified: boolean;
  /** Hyphenate, using the book's own language. */
  hyphenate: boolean;
  flow: Flow;
  notes: NotesPlacement;
  /** Turn the page by clicking its outer thirds. */
  clickToTurn: boolean;
  /** Hide everything but the text while reading. */
  hideChrome: boolean;
  /** Spoken words per minute, 120–320. */
  speechRate: number;
  /** Voice identifier from the system, or null for its default. */
  speechVoice: string | null;
  /** Two pages and a gutter when the window is wide enough for them. */
  spread: boolean;
  /** The contents stand along the leading edge. */
  contents: boolean;
  /** The ink a new mark is made in. */
  ink: MarkerInk;
  /** Language translations are asked for, as a BCP-47 tag. */
  translateTo: string;
  /** The language the interface speaks. Null follows the system. */
  lang: Lang | null;
  /** The voice a book is narrated in. Null means the best the machine has for
   * the book's own language. */
  voice: string | null;
  /** What a footnote does to a reading aloud. */
  footnoteSpeech: FootnoteSpeech;
  /** Silence after a sentence, a paragraph and a section, in milliseconds.
   * These are the difference between a robot and a reader. */
  pauseSentence: number;
  pauseParagraph: number;
  pauseSection: number;
}

export const DEFAULT_SETTINGS: Settings = {
  stock: "auto",
  face: "literata",
  size: 19,
  measure: 66,
  leading: 1.63,
  paragraphSpace: 0,
  justified: false,
  hyphenate: true,
  flow: "page",
  notes: "margin",
  clickToTurn: true,
  hideChrome: true,
  speechRate: 190,
  speechVoice: null,
  spread: true,
  contents: true,
  ink: "rubric",
  translateTo: "en",
  lang: null,
  voice: null,
  footnoteSpeech: "after",
  pauseSentence: 250,
  pauseParagraph: 600,
  pauseSection: 1500,
};

/** A place kept, as distinct from a passage marked. In the interface this is a
 * ribbon at the head of the page, not a highlight. */
export interface Bookmark {
  id: string;
  book_id: string;
  chapter: number;
  offset: number;
  /** The first words of the page it was placed on, so the list reads. */
  label: string;
  created_at: number;
}

/** The reading log, kept as a page of the colophon rather than a dashboard. */
export interface LogSummary {
  /** Unix day → minutes read that day, most recent last. */
  days: { day: number; minutes: number }[];
  total_minutes: number;
  books_started: number;
  books_finished: number;
  /** Longest run of consecutive days with any reading. */
  streak: number;
}

/** One row of an OPDS catalogue: either another catalogue or a book. */
export interface CatalogueEntry {
  kind: "catalogue" | "book";
  title: string;
  authors: string[];
  summary: string | null;
  /** Where following this row leads: a catalogue URL or a download URL. */
  href: string;
  format: Format | null;
}

export interface Catalogue {
  title: string;
  url: string;
  /** Address that accepts a query, when the catalogue advertises one. */
  search: string | null;
  entries: CatalogueEntry[];
  /** Paging, when the catalogue offers it. */
  next: string | null;
}

/** A document served whole to the interface, for formats Rubric shows rather
 * than reflows: fixed-layout PDF and CBZ. Base64 because it crosses IPC. */
export interface RawDocument {
  mime: string;
  base64: string;
}

/** A passage and what another language makes of it. */
export interface Translation {
  original: string;
  /** Detected source language, when the service reports one. */
  from: string | null;
  to: string;
  text: string;
  /** Who translated it, stated plainly under the result. */
  service: string;
}

/* ---- Narration ---------------------------------------------------------- */

/** Where a voice comes from, which is also what it costs. */
export type VoiceKind = "system" | "neural" | "cloud";

export interface Voice {
  id: string;
  name: string;
  /** BCP-47 tags it speaks well. A voice is never offered for a language it
   * cannot hold — an English voice reading Russian is the worst thing this
   * feature can do. */
  languages: string[];
  kind: VoiceKind;
  /** Stated plainly to the reader: "on this Mac", "needs a DeepL-style key",
   * "460 MB to download". */
  note: string;
  /** Set for a voice that must be fetched before it can speak. */
  download: { bytes: number; installed: boolean } | null;
}

export type NarrationState = "none" | "queued" | "rendering" | "ready" | "failed";

export interface NarrationStatus {
  book_id: string;
  state: NarrationState;
  /** Chapters finished, of the whole book. */
  done: number;
  total: number;
  /** Audio produced so far. */
  seconds: number;
  voice: string | null;
  /** A sentence for the reader when something went wrong. */
  message: string | null;
}

/** One spoken span, tying the audio back to the text it came from. This is what
 * lets the page follow the voice, and the voice resume where the eye stopped. */
export interface Timing {
  /** Character offsets into the chapter's visible text. */
  start: number;
  end: number;
  /** Seconds into this chapter's audio. */
  at: number;
  seconds: number;
}

/** What a footnote does to a reading aloud. */
export type FootnoteSpeech = "skip" | "after" | "inline";

/** How an audiobook leaves the application. */
export type AudioExport = "m4b" | "chapters";
