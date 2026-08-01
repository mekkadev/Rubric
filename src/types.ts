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

export interface Highlight {
  id: string;
  book_id: string;
  chapter: number;
  start: number;
  end: number;
  text: string;
  note: string | null;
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
 * what a Mac application is expected to do and therefore the default. */
export type Stock = "auto" | "paper" | "dusk" | "night";

/** What `auto` resolves to. Only these reach the document element. */
export type ResolvedStock = Exclude<Stock, "auto">;

/** Reading faces the reader may choose. The interface stays Literata. */
export type Face = "literata" | "garamond" | "vollkorn";

export interface Settings {
  stock: Stock;
  face: Face;
  /** Body size in px, 16–24. */
  size: number;
  /** Measure in characters, 54–78. */
  measure: number;
}

export const DEFAULT_SETTINGS: Settings = {
  stock: "auto",
  face: "literata",
  size: 19,
  measure: 66,
};
