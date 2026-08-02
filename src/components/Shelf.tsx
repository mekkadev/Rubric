/* A shelf: one heading and a row of covers under it.
 *
 * A row scrolls sideways when it overflows. It never wraps — a wrapped row
 * turns a shelf into a grid, and a grid of two hundred covers is not something
 * a reader browses, it is something they give up on. The index, which is the
 * other way of looking at this library, is what two hundred books are for.
 *
 * A card is a cover with the title and the author set under it. It lifts a
 * little under the pointer, which is the whole of its state: no border appears,
 * nothing changes colour, and the cover does not zoom.
 *
 * ---- Books with no cover --------------------------------------------------
 *
 * Most libraries are half unillustrated, and a grey rectangle where a cover
 * should be is a card that says the software failed. A book with no cover gets
 * a card set in type instead — its title and its author, on a real paper stock,
 * ruled the way a title page is ruled. The stock is chosen from the book's own
 * id, so a given book always sits on the same paper and a shelf of them reads
 * as a shelf of different books rather than as a repeated swatch.
 *
 * The stocks are not restated here. Their values are read at runtime out of
 * tokens.css, which is where every colour in this application is written, and
 * applied to the card as custom properties; a plate is then set in `--ink` on
 * `--paper` exactly as any other surface is. Change a stock in tokens.css and
 * the plates change with it. */

import { useMemo, type CSSProperties } from "react";
import { useLang, type Words } from "../hooks/useLang";
import type { BookSummary, ResolvedStock } from "../types";
import "../styles/shell.css";

/* ---- Reading a stock out of tokens.css ---------------------------------- */

/** The names that make a paper: a ground, an ink, and the reader's vermilion.
 * Everything else about a stock — type, motion, controls — is not a plate's
 * business. */
const PALETTE = [
  "--paper",
  "--surface",
  "--ink",
  "--ink-muted",
  "--rule",
  "--rubric",
  "--ink-ochre",
  "--ink-verdigris",
  "--ink-azure",
] as const;

const held = new Map<string, CSSProperties>();

/** The custom properties a stock sets, as they stand in tokens.css.
 *
 * The stocks are declared on the document element, so they cannot simply be
 * inherited by a card halfway down the page: this reads the declarations
 * themselves out of the stylesheet and hands them back to be set on one
 * element. Nothing is hard-coded, and an unreadable stylesheet gives back
 * nothing at all, which leaves the element on the stock it already had. */
export function stockTokens(stock: ResolvedStock): CSSProperties {
  const cached = held.get(stock);
  if (cached) return cached;
  const found: Record<string, string> = {};
  if (typeof document !== "undefined") {
    // `paper` is the base declaration and carries no attribute of its own.
    const wanted = stock === "paper" ? null : `[data-stock="${stock}"]`;
    for (const sheet of Array.from(document.styleSheets)) {
      let rules: CSSRuleList;
      try {
        rules = sheet.cssRules;
      } catch {
        // A stylesheet from another origin. There are none, but asking is free.
        continue;
      }
      for (const rule of Array.from(rules)) {
        if (!(rule instanceof CSSStyleRule)) continue;
        const selector = rule.selectorText;
        const base = /(^|,)\s*:root\s*(,|$)/.test(selector);
        if (!(base || (wanted !== null && selector.includes(wanted)))) continue;
        // A stock's own block comes after the base one, so it wins, as it does
        // in the cascade.
        for (const name of PALETTE) {
          const value = rule.style.getPropertyValue(name).trim();
          if (value) found[name] = value;
        }
      }
    }
  }
  const made = found as CSSProperties;
  held.set(stock, made);
  return made;
}

/** The papers a plate may be set on. The dark stocks are left out: a plate is a
 * printed title page, and the shell it sits on is already dark. */
const PLATE_STOCKS: readonly ResolvedStock[] = ["paper", "linen", "newsprint", "sepia", "dusk"];

/** The same book always gets the same paper. */
function plateStock(id: string): ResolvedStock {
  let sum = 0;
  for (let at = 0; at < id.length; at += 1) sum = (sum * 31 + id.charCodeAt(at)) % 100_003;
  return PLATE_STOCKS[sum % PLATE_STOCKS.length] ?? "paper";
}

/* ---- What a card says --------------------------------------------------- */

/* Each of these is handed the words rather than reaching for them: they are
 * called from the hero as well as from a card, and both of those already hold
 * the hook. A figure is never pasted into a sentence here — the count goes to
 * the message as a parameter and the message chooses its own plural. */

/** The word for a format, as the catalogue sets it. */
export const formatWord = (w: Words, format: BookSummary["format"]): string =>
  w.t(`format.${format}`);

/** Characters to the word, counting the space after it. The engine stores
 * characters; a length in words is what can be weighed. */
const CHARS_PER_WORD = 5.6;

/** Rounded to a figure the estimate can honestly carry. */
export function roundWords(chars: number): number {
  const words = chars / CHARS_PER_WORD;
  if (words >= 10_000) return Math.round(words / 1_000) * 1_000;
  if (words >= 1_000) return Math.round(words / 100) * 100;
  return Math.max(10, Math.round(words / 10) * 10);
}

export function lengthWord(w: Words, chars: number | null | undefined): string {
  if (typeof chars !== "number" || chars <= 0) return "";
  return w.t("book.words", { count: roundWords(chars) });
}

/** How far in, in the words the index uses. Empty for a book never opened. */
export function progressWord(w: Words, percent: number | null | undefined): string {
  if (typeof percent !== "number") return "";
  const share = Math.min(1, Math.max(0, percent));
  return share >= 1
    ? w.t("book.finished")
    : w.t("book.percentIn", { percent: w.percent(share) });
}

/** The name of a language in the interface's own language, falling back to the
 * tag when the system will not name it. */
export function languageWord(w: Words, tag: string | null): string {
  if (!tag) return "";
  try {
    return new Intl.DisplayNames(w.tag, { type: "language" }).of(tag) ?? tag;
  } catch {
    return tag;
  }
}

/* ---- The face of a card ------------------------------------------------- */

export interface PlateProps {
  book: BookSummary;
  /** The cover, where the engine has one. */
  cover: string | null;
}

/** What fills the art panel of a card or of the hero: the cover, or — for a
 * book that has none — the book set in type on its own paper. */
export function Plate({ book, cover }: PlateProps) {
  const words = useLang();
  const stock = useMemo(() => stockTokens(plateStock(book.id)), [book.id]);

  if (cover) return <img className="plate__cover" src={cover} alt="" />;

  return (
    <span className="plate" style={stock}>
      <span className="plate__title">{book.title}</span>
      <span className="plate__rule" />
      <span className="plate__author">{book.authors.join(", ")}</span>
      <span className="plate__foot furniture">{formatWord(words, book.format)}</span>
    </span>
  );
}

/* ---- The shelf ---------------------------------------------------------- */

export interface ShelfProps {
  /** The furniture heading over the row. */
  title: string;
  books: readonly BookSummary[];
  /** Cover addresses by book id, for the books that have one. */
  covers: Record<string, string>;
  onOpen: (id: string) => void;
}

export function Shelf({ title, books, covers, onOpen }: ShelfProps) {
  const words = useLang();
  if (books.length === 0) return null;

  return (
    <section className="shelf" aria-label={title}>
      <h2 className="furniture shelf__title">{title}</h2>
      <div className="shelf__row">
        {books.map((book) => (
          <button
            key={book.id}
            type="button"
            className="card"
            onClick={() => onOpen(book.id)}
            aria-label={[
              book.title,
              book.authors.join(", "),
              progressWord(words, book.progress?.percent),
            ]
              .filter(Boolean)
              .join(", ")}
          >
            <span className="card__art">
              <Plate book={book} cover={covers[book.id] ?? null} />
            </span>
            <span className="card__title">{book.title}</span>
            <span className="card__author">{book.authors.join(", ")}</span>
          </button>
        ))}
      </div>
    </section>
  );
}
