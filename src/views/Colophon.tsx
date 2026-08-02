/* The colophon: a statement of how this copy is set and where it came from.
 *
 * It is not the settings screen and no longer pretends to be one — that is
 * Settings.tsx, which the last line here leads to. A colophon states; it does
 * not adjust. Printers have been putting one at the back of a book for five
 * hundred years for exactly this reason: the reader who wants to know what
 * they are holding can find out, and nobody else is troubled by it. */

import { useCallback, useEffect, useState } from "react";
import { useShell } from "../App";
import { api } from "../lib/ipc";
import { FACES, STOCKS, type BookSummary, type Format, type ResolvedStock } from "../types";
import { Button } from "../components/ui";
import "../styles/colophon.css";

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

const setting = (n: number) => Math.round(n * 10) / 10;

export function Colophon({ bookId }: { bookId?: string | null }) {
  const { go, settings } = useShell();
  const [book, setBook] = useState<BookSummary | null>(null);
  const [system, setSystem] = useState<ResolvedStock>("paper");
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

  // `auto` is not a stock, it is a rule; the colophon has to state the paper
  // actually in the machine.
  useEffect(() => {
    if (typeof window === "undefined") return;
    const dark = window.matchMedia("(prefers-color-scheme: dark)");
    const apply = () => setSystem(dark.matches ? "night" : "paper");
    apply();
    dark.addEventListener("change", apply);
    return () => dark.removeEventListener("change", apply);
  }, []);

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
  const stock = settings.stock === "auto" ? system : settings.stock;
  const stockName = STOCKS.find((paper) => paper.key === stock)?.name ?? "Paper";
  const leading = setting(settings.size * settings.leading);
  const words = book ? roundWords(book.char_count / CHARS_PER_WORD) : 0;

  return (
    <main className="colophon">
      <p className="colophon__head furniture">colophon</p>

      {book && <h1 className="colophon__title">{book.title}</h1>}
      {book && book.authors.length > 0 && (
        <p className="colophon__author">{book.authors.join(", ")}</p>
      )}

      <p className="colophon__prose">
        Set in {faceName} at <span className="tnum">{settings.size}</span> point over{" "}
        <span className="tnum">{leading}</span>, measure{" "}
        <span className="tnum">{settings.measure}</span> characters,{" "}
        {settings.justified ? "justified" : "ragged right"}, on {stockName}.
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
          No book is open. The setting stated above holds for every book in the library.
        </p>
      )}

      <p className="colophon__device" aria-hidden="true">
        ❦
      </p>

      {/* The two ways out. They were words in the sentence above until §6b, and
        * a word in a sentence is a word in a sentence: they stand under it now,
        * each with a boundary of its own. */}
      <p className="colophon__aside">
        The face, the size, the measure and the paper are changed in the settings.
      </p>

      <p className="colophon__exit">
        <Button tone="secondary" onClick={() => go({ kind: "settings", bookId: id })}>
          Settings
        </Button>
        <Button tone="secondary" onClick={leave}>
          {id ? "Back to the book" : "Back to the library"}
        </Button>
      </p>
    </main>
  );
}
