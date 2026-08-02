/* The colophon: a statement of how this copy is set and where it came from.
 *
 * It is not the settings screen and no longer pretends to be one — that is
 * Settings.tsx, which the last line here leads to. A colophon states; it does
 * not adjust. Printers have been putting one at the back of a book for five
 * hundred years for exactly this reason: the reader who wants to know what
 * they are holding can find out, and nobody else is troubled by it.
 *
 * The two statements are whole sentences in the catalogue rather than figures
 * pasted between clauses. A setting stated in English puts the face first and
 * the paper last; that is not the order in every language, and a colophon read
 * in the wrong order is a colophon that reads as a machine wrote it. The
 * figures inside them arrive already formatted, and the paragraphs are set in
 * the tabular figures the rest of the page uses. */

import { useCallback, useEffect, useState } from "react";
import { useShell } from "../App";
import { useLang, useLangSetting } from "../hooks/useLang";
import { api } from "../lib/ipc";
import type { BookSummary, ResolvedStock } from "../types";
import { Button } from "../components/ui";
import "../styles/colophon.css";

const CHARS_PER_WORD = 5.6;
const WORDS_PER_MINUTE = 250;

/** Rounded to a figure the reader can trust, not to the character. */
function roundWords(words: number): number {
  if (words >= 10_000) return Math.round(words / 1_000) * 1_000;
  if (words >= 1_000) return Math.round(words / 100) * 100;
  return Math.round(words / 10) * 10;
}

const setting = (n: number) => Math.round(n * 10) / 10;

export function Colophon({ bookId }: { bookId?: string | null }) {
  const { go, settings } = useShell();
  /* The interface's language, settled by the page in front. See Index.tsx. */
  useLangSetting(settings.lang);
  const w = useLang();
  const { t } = w;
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

  const stock = settings.stock === "auto" ? system : settings.stock;
  const words = book ? roundWords(book.char_count / CHARS_PER_WORD) : 0;

  /** How long the book takes to read, as an estimate and not a measurement. */
  const reading = t("duration.about", {
    duration: w.duration(Math.max(1, Math.round(words / WORDS_PER_MINUTE / 5) * 5) * 60),
  });

  const how = {
    face: t(`face.${settings.face}`),
    size: w.number(settings.size),
    leading: w.number(setting(settings.size * settings.leading)),
    measure: w.number(settings.measure),
    stock: t(`stock.${stock}`),
  };

  return (
    <main className="colophon">
      <p className="colophon__head furniture">{t("colophon.title")}</p>

      {book && <h1 className="colophon__title">{book.title}</h1>}
      {book && book.authors.length > 0 && (
        <p className="colophon__author">{book.authors.join(", ")}</p>
      )}

      <p className="colophon__prose tnum">
        {t(settings.justified ? "colophon.setting.justified" : "colophon.setting.ragged", how)}
      </p>

      {book ? (
        <p className="colophon__aside tnum">
          {t("colophon.copy", {
            count: book.chapter_count,
            format: t(`colophon.format.${book.format}`),
            source: book.source,
            words: w.approximate(words),
            reading,
          })}
        </p>
      ) : (
        <p className="colophon__aside">{t("colophon.noBook")}</p>
      )}

      <p className="colophon__device" aria-hidden="true">
        ❦
      </p>

      {/* The two ways out. They were words in the sentence above until §6b, and
        * a word in a sentence is a word in a sentence: they stand under it now,
        * each with a boundary of its own. */}
      <p className="colophon__aside">{t("colophon.changed")}</p>

      <p className="colophon__exit">
        <Button tone="secondary" onClick={() => go({ kind: "settings", bookId: id })}>
          {t("nav.settings")}
        </Button>
        <Button tone="secondary" onClick={leave}>
          {t(id ? "action.backToBook" : "action.backToLibrary")}
        </Button>
      </p>
    </main>
  );
}
