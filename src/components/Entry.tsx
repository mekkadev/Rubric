/* One line of the index: the title, the author, the furniture at the right, and
 * the one action that belongs to a book without being the book.
 *
 * A printed index carries more than titles: what kind of thing the entry is,
 * how long it runs, and — here, where the reader is the one keeping the book —
 * how far into it they have got. Those three sit in the right-hand column, set
 * in figures that do not shift as they change.
 *
 * The line is a Row (DESIGN §6b): the whole width of it fills under the pointer
 * so that it reads as one target, and the control at its end — the way into the
 * studio, where a book is read aloud — keeps its own press. For three versions
 * that control was the word AUDIOBOOK set in muted ink on every row, which is
 * prose, and prose is not pressable. It is a quiet button now, which is the
 * tone §6b keeps for an action living inside a row of a list.
 *
 * A book still arriving holds its own line, with what is happening to it in
 * words where the author would be; nothing about it is pressable, because a
 * book that is still being fetched cannot be opened. A book the engine refused
 * keeps the refusal word for word, names the address it was refused on, and
 * carries two controls: one to run it again, one to take the line away. */

import { useRef, type KeyboardEvent, type MouseEvent, type ReactNode } from "react";
import { Button, Row } from "./ui";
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
  /** Where the line leads. Without it the line is not pressable at all, which
   * is what a book still arriving is. */
  onChoose?: (mods: { shift: boolean; meta: boolean }) => void;
  onHover: (over: boolean) => void;
  /** What this book has been read aloud into, in the furniture's own words.
   * Empty for the greater part of a library, which has never been asked. */
  aside?: string;
  /** The way into the studio for this book. */
  onAudiobook?: () => void;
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

  /* A Row's press hands over no event, and choosing several books is a press
   * with a modifier held. The keystroke or the click that opened the row is
   * kept here as it passes, and read back when the press arrives a moment
   * later: mousedown always precedes click, and Return on the row's own button
   * is a keydown before it is a click. */
  const mods = useRef({ shift: false, meta: false });
  const remember = (event: MouseEvent | KeyboardEvent) => {
    mods.current = { shift: event.shiftKey, meta: event.metaKey || event.ctrlKey };
  };

  /* The three short columns of apparatus, each kept in its own place whether or
   * not it has anything to say: they are set to a fixed width so that they line
   * up down the page, and a missing one leaves its column rather than moving
   * the others along. */
  const formatWord = ready && props.format ? FORMAT_WORD[props.format] : "";
  const lengthWord = ready ? length(props.chars) : "";
  const folioWord = ready ? progress(props.percent) : "";
  const marked = Boolean(formatWord || lengthWord || folioWord);

  /* What stands beside the title: the author, or — while a book is arriving —
   * the short word for what is happening to it. A refusal is not put here; it
   * is a sentence from the engine and it goes on the line below, whole. */
  const said = ready ? props.authors.join(", ") : state.kind === "working" ? state.words : "";

  const trailing: ReactNode =
    state.kind === "failed" ? (
      <>
        <Button tone="quiet" onClick={props.onRetry}>
          Try again
        </Button>
        <Button tone="quiet" onClick={props.onDismiss}>
          Take it off the list
        </Button>
      </>
    ) : ready && props.onAudiobook ? (
      <Button tone="quiet" onClick={props.onAudiobook} aria-label={`Audiobook of ${props.title}`}>
        Audiobook
      </Button>
    ) : null;

  /* The second line: the engine's refusal word for word and the address it was
   * refused on, or what the book has been read aloud into. A line has at most
   * one of the two. */
  const note: ReactNode =
    state.kind === "failed" ? (
      <>
        <span className="entry-refusal">{state.words}</span> {state.address}
      </>
    ) : (
      props.aside || undefined
    );

  const onChoose = props.onChoose;

  return (
    <li
      id={props.domId}
      className="entry"
      data-chosen={props.chosen || undefined}
      data-current={props.current || undefined}
      data-muted={!ready || undefined}
      onMouseEnter={() => props.onHover(true)}
      onMouseLeave={() => props.onHover(false)}
      onMouseDownCapture={remember}
      onKeyDownCapture={remember}
    >
      <Row
        title={
          <span className="entry-line">
            <span className="entry-title">{props.title}</span>
            <span className={ready ? "entry-author" : "entry-words"}>{said}</span>
          </span>
        }
        note={note}
        value={
          marked ? (
            <span className="entry-marks">
              <span className="entry-format furniture">{formatWord}</span>
              <span className="entry-length tnum">{lengthWord}</span>
              <span className="entry-folio tnum">{folioWord}</span>
            </span>
          ) : undefined
        }
        trailing={trailing}
        selected={props.current}
        label={[
          props.title,
          said,
          state.kind === "failed" ? state.words : "",
          formatWord,
          lengthWord,
          folioWord,
          props.chosen ? "chosen" : "",
        ]
          .filter(Boolean)
          .join(", ")}
        onSelect={onChoose ? () => onChoose(mods.current) : undefined}
      />

      {props.cover !== null && <img className="entry-cover" src={props.cover} alt="" />}
    </li>
  );
}
