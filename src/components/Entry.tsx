/* One line of the index: the title, the author, and the furniture at the right.
 *
 * A printed index carries more than titles: what kind of thing the entry is,
 * how long it runs, and — here, where the reader is the one keeping the book —
 * how far into it they have got. Those three sit in the right-hand columns,
 * set in figures that do not shift as they change.
 *
 * A book still arriving holds its own line, with what is happening to it in
 * words where the author would be. A book the engine refused keeps the refusal
 * word for word, names the address it was refused on, and offers to try it
 * again. */

import type { Format } from "../types";

export type EntryState =
  | { kind: "ready" }
  | { kind: "working"; words: string }
  /** `words` is the engine's own message; `address` is what it failed on. */
  | { kind: "failed"; words: string; address: string };

export interface EntryProps {
  domId: string;
  title: string;
  authors: string[];
  /** The file this copy is. Null on a line that is not yet a book. */
  format?: Format | null;
  /** Characters of text, shown as a rounded count of words. */
  chars?: number | null;
  /** Of the whole book, 0–1. Null for a book that has not been opened. */
  percent: number | null;
  state: EntryState;
  /** Chosen, as one of possibly several, for removal. */
  chosen: boolean;
  /** Where the keyboard is. */
  current: boolean;
  /** Shown in the outer margin. Null unless this entry is the revealed one. */
  cover: string | null;
  onChoose: (mods: { shift: boolean; meta: boolean }) => void;
  onHover: (over: boolean) => void;
  /** Refused lines only. */
  onRetry?: () => void;
  onDismiss?: () => void;
}

/** The word for a format, as the catalogue sets it. */
const FORMAT_WORD: Record<Format, string> = {
  epub: "epub",
  fb2: "fb2",
  mobi: "mobi",
  azw3: "azw3",
  pdf: "pdf",
  txt: "text",
  html: "html",
  markdown: "markdown",
  cbz: "comics",
  unknown: "file",
};

/* English averages this many characters to the word, counting the space after
 * it. The engine stores characters, and a length in words is what a reader can
 * actually weigh. */
const CHARS_PER_WORD = 5.6;

const decimal = new Intl.NumberFormat();

/** Rounded to a figure the estimate can honestly carry. */
function length(chars: number | null | undefined): string {
  if (typeof chars !== "number" || chars <= 0) return "";
  const words = chars / CHARS_PER_WORD;
  const rounded =
    words >= 10_000
      ? Math.round(words / 1_000) * 1_000
      : words >= 1_000
        ? Math.round(words / 100) * 100
        : Math.max(10, Math.round(words / 10) * 10);
  return `${decimal.format(rounded)} words`;
}

/** A book read to the end says so; one never opened says nothing at all. */
function progress(percent: number | null): string {
  if (percent === null) return "";
  const share = Math.round(Math.min(1, Math.max(0, percent)) * 100);
  return share >= 100 ? "finished" : `${share}%`;
}

export function Entry(props: EntryProps) {
  const { state } = props;
  const ready = state.kind === "ready";

  return (
    <li
      id={props.domId}
      className="entry"
      role="option"
      aria-selected={props.chosen}
      data-chosen={props.chosen || undefined}
      data-current={props.current || undefined}
      data-muted={!ready || undefined}
      onClick={(event) =>
        props.onChoose({ shift: event.shiftKey, meta: event.metaKey || event.ctrlKey })
      }
      onMouseEnter={() => props.onHover(true)}
      onMouseLeave={() => props.onHover(false)}
    >
      <span className="entry-title">{props.title}</span>

      {ready ? (
        <span className="entry-author">{props.authors.join(", ")}</span>
      ) : (
        <span className="entry-words">{state.words}</span>
      )}

      {ready && (
        <span className="entry-marks">
          {props.format && <span className="entry-format furniture">{FORMAT_WORD[props.format]}</span>}
          <span className="entry-length tnum">{length(props.chars)}</span>
          <span className="entry-folio tnum">{progress(props.percent)}</span>
        </span>
      )}

      {state.kind === "failed" && (
        <p className="entry-address">
          {state.address}
          <span className="entry-again">
            <button
              type="button"
              className="furniture entry-word"
              onClick={(event) => {
                event.stopPropagation();
                props.onRetry?.();
              }}
            >
              try again
            </button>
            <button
              type="button"
              className="furniture entry-word"
              onClick={(event) => {
                event.stopPropagation();
                props.onDismiss?.();
              }}
            >
              take it off the list
            </button>
          </span>
        </p>
      )}

      {props.cover !== null && <img className="entry-cover" src={props.cover} alt="" />}
    </li>
  );
}
