/* A statement of how this copy is set and where it came from; it states, it
 * does not adjust. The two statements are whole sentences in the catalogue
 * rather than figures pasted between clauses, because the order of the clauses
 * is not the same in every language. */

import { useCallback, useEffect, useState } from "react";
import { useShell } from "../App";
import { useLang, useLangSetting } from "../hooks/useLang";
import { api } from "../lib/ipc";
import type { BookSummary, ResolvedStock } from "../types";
import { Button } from "../components/ui";
import "../styles/colophon.css";

const CHARS_PER_WORD = 5.6;
const WORDS_PER_MINUTE = 250;

function roundWords(words: number): number {
  if (words >= 10_000) return Math.round(words / 1_000) * 1_000;
  if (words >= 1_000) return Math.round(words / 100) * 100;
  return Math.round(words / 10) * 10;
}

const setting = (n: number) => Math.round(n * 10) / 10;

export function Colophon({ bookId }: { bookId?: string | null }) {
  const { go, settings } = useShell();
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

  // `auto` is a rule, not a stock: state the paper actually in the machine.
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
