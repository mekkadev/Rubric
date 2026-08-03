/* The folio. It counts within the chapter, not within the book: a chapter of a
 * reflowed book has no fixed number of pages, so "147" alone would mean
 * nothing. Every figure is tabular, so none shifts as it changes. */

import { useLang, type Words } from "../hooks/useLang";

export interface FolioProps {
  /** Page within the chapter, counted from one. */
  page: number;
  /** Pages the chapter runs to. */
  pages: number;
  /** Through the whole book, 0–1. */
  percent: number;
  /** Left in this chapter, at a reader's pace. */
  minutes: number;
}

export function Folio({ page, pages, percent, minutes }: FolioProps) {
  const words = useLang();
  const share = Math.max(0, Math.min(1, percent));
  return (
    <footer className="folio">
      <span>{remaining(words, minutes)}</span>
      <span className="folio__number">
        <span className="folio__rule" aria-hidden="true" />
        <span className="tnum">{words.t("reader.pageOf", { page, pages })}</span>
        <span className="tnum">{words.percent(share)}</span>
      </span>
    </footer>
  );
}

function remaining(w: Words, minutes: number): string {
  if (minutes < 1) return w.t("reader.underAMinuteLeft");
  return w.t("reader.minutesLeft", { count: minutes });
}
