/* The colophon: a statement of how this copy is set.
 *
 * The adjustable values sit inside the sentence rather than in a column of
 * controls — each is a word the reader can click, or step with the arrow keys
 * once it has focus. Every change goes straight through the shell. */

import { useCallback, useEffect, useState } from "react";
import { useShell } from "../App";
import { api } from "../lib/ipc";
import type { BookSummary, Face, Format, Stock } from "../types";
import "../styles/colophon.css";

const FACES: readonly { key: Face; name: string }[] = [
  { key: "literata", name: "Literata" },
  { key: "garamond", name: "EB Garamond" },
  { key: "vollkorn", name: "Vollkorn" },
];

const FACE_KEYS: readonly Face[] = FACES.map((face) => face.key);
const STOCKS: readonly Stock[] = ["auto", "paper", "dusk", "night"];

const SIZE_MIN = 16;
const SIZE_MAX = 24;
const MEASURE_MIN = 54;
const MEASURE_MAX = 78;

/** The leading App derives from the body size; stated here, not adjusted. */
const LEADING_RATIO = 1.63;

const CHARS_PER_WORD = 5.6;
const WORDS_PER_MINUTE = 250;

const FORMAT_WORDS: Record<Format, string> = {
  epub: "an EPUB",
  fb2: "an FB2",
  mobi: "a MOBI",
  azw3: "an AZW3",
  pdf: "a PDF",
  txt: "a plain text file",
  html: "an HTML file",
  markdown: "a Markdown file",
  cbz: "a comic archive",
  unknown: "a file of no known format",
};

const decimal = new Intl.NumberFormat();

function cycle<T>(items: readonly T[], current: T, delta: number): T {
  const at = items.indexOf(current);
  if (at < 0) return items[0] ?? current;
  return items[(at + delta + items.length) % items.length] ?? current;
}

const clamp = (n: number, lo: number, hi: number) => Math.min(hi, Math.max(lo, n));
const wrap = (n: number, lo: number, hi: number) => (n > hi ? lo : n < lo ? hi : n);

/** Rounded to a figure the reader can trust, not to the character. */
function roundWords(words: number): number {
  if (words >= 10_000) return Math.round(words / 1_000) * 1_000;
  if (words >= 1_000) return Math.round(words / 100) * 100;
  return Math.round(words / 10) * 10;
}

function reading(words: number): string {
  const minutes = Math.max(1, Math.round(words / WORDS_PER_MINUTE / 5) * 5);
  if (minutes < 60) return `about ${minutes} minutes`;
  const hours = Math.floor(minutes / 60);
  const rest = minutes % 60;
  const spell = hours === 1 ? "an hour" : `${hours} hours`;
  return rest === 0 ? `about ${spell}` : `about ${spell} and ${rest} minutes`;
}

interface ValueProps {
  label: string;
  words: string;
  /** Present when the value is a number, so it announces as one. */
  range?: { now: number; min: number; max: number };
  onStep: (delta: number) => void;
  onAdvance: () => void;
}

function Value({ label, words, range, onStep, onAdvance }: ValueProps) {
  return (
    <button
      type="button"
      className="colophon__value tnum"
      role={range ? "spinbutton" : undefined}
      aria-label={range ? label : `${label}: ${words}`}
      aria-valuenow={range?.now}
      aria-valuemin={range?.min}
      aria-valuemax={range?.max}
      aria-valuetext={range ? words : undefined}
      onClick={onAdvance}
      onKeyDown={(event) => {
        const delta =
          event.key === "ArrowUp" || event.key === "ArrowRight"
            ? 1
            : event.key === "ArrowDown" || event.key === "ArrowLeft"
              ? -1
              : 0;
        if (delta === 0) return;
        event.preventDefault();
        onStep(delta);
      }}
    >
      {words}
    </button>
  );
}

export function Colophon({ bookId }: { bookId?: string | null }) {
  const { go, settings, update } = useShell();
  const [book, setBook] = useState<BookSummary | null>(null);
  const id = bookId ?? null;

  useEffect(() => {
    if (!id) {
      setBook(null);
      return;
    }
    let live = true;
    void api()
      .then((engine) => engine.libraryList())
      .then((list) => live && setBook(list.find((entry) => entry.id === id) ?? null))
      .catch(() => live && setBook(null));
    return () => {
      live = false;
    };
  }, [id]);

  const leave = useCallback(
    () => go(id ? { kind: "reader", bookId: id } : { kind: "index" }),
    [go, id],
  );

  useEffect(() => {
    const onKey = (event: KeyboardEvent) => {
      if (event.key !== "Escape") return;
      const target = event.target;
      if (target instanceof HTMLInputElement || target instanceof HTMLTextAreaElement) return;
      leave();
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [leave]);

  const faceName = FACES.find((face) => face.key === settings.face)?.name ?? "Literata";
  const leading = Math.round(settings.size * LEADING_RATIO);
  const words = book ? roundWords(book.char_count / CHARS_PER_WORD) : 0;

  return (
    <main className="colophon">
      <p className="colophon__head furniture">colophon</p>

      {book && <h1 className="colophon__title">{book.title}</h1>}
      {book && book.authors.length > 0 && (
        <p className="colophon__author">{book.authors.join(", ")}</p>
      )}

      <p className="colophon__prose">
        Set in{" "}
        <Value
          label="Reading face"
          words={faceName}
          onStep={(delta) => update({ face: cycle(FACE_KEYS, settings.face, delta) })}
          onAdvance={() => update({ face: cycle(FACE_KEYS, settings.face, 1) })}
        />{" "}
        at{" "}
        <Value
          label="Body size in points"
          words={`${settings.size}`}
          range={{ now: settings.size, min: SIZE_MIN, max: SIZE_MAX }}
          onStep={(delta) => update({ size: clamp(settings.size + delta, SIZE_MIN, SIZE_MAX) })}
          onAdvance={() => update({ size: wrap(settings.size + 1, SIZE_MIN, SIZE_MAX) })}
        />{" "}
        point over <span className="tnum">{leading}</span>, measure{" "}
        <Value
          label="Measure in characters"
          words={`${settings.measure}`}
          range={{ now: settings.measure, min: MEASURE_MIN, max: MEASURE_MAX }}
          onStep={(delta) =>
            update({ measure: clamp(settings.measure + delta, MEASURE_MIN, MEASURE_MAX) })
          }
          onAdvance={() =>
            update({ measure: wrap(settings.measure + 2, MEASURE_MIN, MEASURE_MAX) })
          }
        />{" "}
        characters, on{" "}
        <Value
          label="Paper stock"
          words={settings.stock}
          onStep={(delta) => update({ stock: cycle(STOCKS, settings.stock, delta) })}
          onAdvance={() => update({ stock: cycle(STOCKS, settings.stock, 1) })}
        />
        .
      </p>

      {book ? (
        <p className="colophon__aside">
          This copy is {FORMAT_WORDS[book.format]} from {book.source}. It runs to{" "}
          <span className="tnum">{book.chapter_count}</span>
          {book.chapter_count === 1 ? " chapter" : " chapters"}, some{" "}
          <span className="tnum">{decimal.format(words)}</span> words, {reading(words)} of reading.
        </p>
      ) : (
        <p className="colophon__aside">
          No book is open. These settings hold for every book in the library.
        </p>
      )}

      <p className="colophon__device" aria-hidden="true">
        ❦
      </p>

      <p className="colophon__exit">
        <button type="button" className="furniture colophon__back" onClick={leave}>
          {id ? "back to the book" : "back to the library"}
        </button>
      </p>
    </main>
  );
}
