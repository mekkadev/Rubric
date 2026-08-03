/* One line of the index. A book still arriving holds its own line and nothing
 * about it is pressable; a book the engine refused keeps the refusal word for
 * word, names the address it was refused on, and carries a retry. */

import { useRef, type KeyboardEvent, type MouseEvent, type ReactNode } from "react";
import { useLang } from "../hooks/useLang";
import { lengthWord } from "./Shelf";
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
  /** Where the line leads. Without it the line is not pressable at all. */
  onChoose?: (mods: { shift: boolean; meta: boolean }) => void;
  onHover: (over: boolean) => void;
  /** What this book has been read aloud into. Empty for most of a library. */
  aside?: string;
  /** The way into the studio for this book. */
  onAudiobook?: () => void;
  /** Refused lines only. */
  onRetry?: () => void;
  onDismiss?: () => void;
}

export function Entry(props: EntryProps) {
  const words = useLang();
  const { t } = words;
  const { state } = props;
  const ready = state.kind === "ready";

  /* A Row's press hands over no event, and choosing several books needs the
   * modifiers. They are caught as the event passes and read back when the press
   * arrives: mousedown always precedes click, and Return on the row's own
   * button is a keydown before it is a click. */
  const mods = useRef({ shift: false, meta: false });
  const remember = (event: MouseEvent | KeyboardEvent) => {
    mods.current = { shift: event.shiftKey, meta: event.metaKey || event.ctrlKey };
  };

  /* Fixed widths, so the three columns line up down the page and a missing one
   * leaves its column empty rather than moving the others along. */
  const formatWord = ready && props.format ? t(`format.${props.format}`) : "";
  const length = ready ? lengthWord(words, props.chars) : "";
  /* A bare share, not the hero's "21% in": this column has no room for the
   * preposition. */
  const folioWord =
    ready && props.percent !== null
      ? props.percent >= 1
        ? t("book.finished")
        : words.percent(Math.max(0, props.percent))
      : "";
  const marked = Boolean(formatWord || length || folioWord);

  /* The author, or while a book is arriving the short word for what is
   * happening to it. A refusal goes on the line below, whole. */
  const said = ready ? props.authors.join(", ") : state.kind === "working" ? state.words : "";

  const trailing: ReactNode =
    state.kind === "failed" ? (
      <>
        <Button tone="quiet" onClick={props.onRetry}>
          {t("action.tryAgain")}
        </Button>
        <Button tone="quiet" onClick={props.onDismiss}>
          {t("entry.dismiss")}
        </Button>
      </>
    ) : ready && props.onAudiobook ? (
      <Button
        tone="quiet"
        onClick={props.onAudiobook}
        aria-label={t("entry.audiobookOf", { title: props.title })}
      >
        {t("action.audiobook")}
      </Button>
    ) : null;

  /* At most one of the two: the engine's refusal and the address it was refused
   * on, or what the book has been read aloud into. */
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
              <span className="entry-length tnum">{length}</span>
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
          length,
          folioWord,
          props.chosen ? t("entry.chosen") : "",
        ]
          .filter(Boolean)
          .join(", ")}
        onSelect={onChoose ? () => onChoose(mods.current) : undefined}
      />

      {props.cover !== null && <img className="entry-cover" src={props.cover} alt="" />}
    </li>
  );
}
