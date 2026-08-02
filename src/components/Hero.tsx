/* The hero: the book the reader is in the middle of, at the top of the library.
 *
 * One panel, in two halves. On the leading side the cover art fills a wide
 * board with the title set over it; beside it the title again, a row of chips
 * saying what kind of book it is and how far in the reader has got, the book's
 * own description where it has one, and the single action this page exists
 * for — Continue reading. It is the one primary control on the library, which
 * is what a primary control means.
 *
 * Under the panel, a row of dots for the other books in progress. Pressing one
 * changes the hero; it does not open anything, because a dot is too small a
 * target to open a book with.
 *
 * The description is the publisher's own, taken from the manifest, and it is
 * fetched only for the book actually being shown. A book whose file carries no
 * description simply has none, and the paragraph is not there — nothing here
 * writes a sentence on a book's behalf. */

import { useEffect, useState } from "react";
import { api } from "../lib/ipc";
import { useLang } from "../hooks/useLang";
import type { BookSummary } from "../types";
import { Button } from "./ui";
import { Plate, formatWord, languageWord, lengthWord, progressWord } from "./Shelf";
import "../styles/shell.css";

export interface HeroProps {
  /** The books in progress, most recently read first. Never empty. */
  books: readonly BookSummary[];
  /** Which of them is showing. */
  at: number;
  onAt: (at: number) => void;
  /** Cover addresses by book id, for the books that have one. */
  covers: Record<string, string>;
  onOpen: (id: string) => void;
}

export function Hero({ books, at, onAt, covers, onOpen }: HeroProps) {
  const words = useLang();
  const { t } = words;
  const book = books[Math.min(at, books.length - 1)] ?? books[0];
  const [said, setSaid] = useState<Record<string, string>>({});

  const id = book?.id ?? null;

  /* The book's own description. One manifest, for the one book showing; the
   * answer is kept, so walking back and forth along the dots asks the engine
   * once for each book and no more. */
  useEffect(() => {
    if (!id) return;
    let live = true;
    void api()
      .then((engine) => engine.openBook(id))
      .then((manifest) => {
        const description = manifest.meta.description?.trim();
        if (!live || !description) return;
        setSaid((were) => (were[id] ? were : { ...were, [id]: description }));
      })
      .catch(() => undefined);
    return () => {
      live = false;
    };
  }, [id]);

  if (!book) return null;

  const chips = [
    formatWord(words, book.format),
    lengthWord(words, book.char_count),
    languageWord(words, book.language),
    progressWord(words, book.progress?.percent),
  ].filter(Boolean);

  const description = said[book.id];
  /* A book already begun is continued; one never opened is begun. The word on
   * the control says which of the two this is. */
  const begun = book.progress !== null;

  return (
    <section className="hero" aria-label={t("hero.label")}>
      <div className="hero__panel">
        <div
          className="hero__art"
          style={
            covers[book.id]
              ? ({ "--hero-art": `url("${covers[book.id]}")` } as React.CSSProperties)
              : undefined
          }
        >
          <Plate book={book} cover={covers[book.id] ?? null} />
          {/* Over the art, as in a jacket. The column beside it names the book
            * for anyone listening, so this is not read out twice. */}
          {covers[book.id] && (
            <span className="hero__over" aria-hidden="true">
              {book.title}
            </span>
          )}
        </div>

        <div className="hero__said">
          <p className="furniture hero__standing">
            {begun ? t("hero.inHand") : t("hero.next")}
          </p>
          <h2 className="hero__title">{book.title}</h2>
          <p className="hero__author">{book.authors.join(", ")}</p>

          <ul className="hero__chips">
            {chips.map((chip) => (
              <li key={chip} className="hero__chip">
                {chip}
              </li>
            ))}
          </ul>

          {description && <p className="hero__description">{description}</p>}

          <div className="hero__act">
            <Button tone="primary" onClick={() => onOpen(book.id)}>
              {begun ? t("hero.continue") : t("hero.start")}
            </Button>
          </div>
        </div>
      </div>

      {books.length > 1 && (
        <div className="hero__dots" role="group" aria-label={t("hero.dots")}>
          {books.map((other, index) => (
            <button
              key={other.id}
              type="button"
              className="hero__dot"
              aria-label={other.title}
              aria-current={other.id === book.id || undefined}
              onClick={() => onAt(index)}
            />
          ))}
        </div>
      )}
    </section>
  );
}
