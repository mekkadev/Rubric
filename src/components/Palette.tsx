/* The command surface: one field at the head of the page and what it found
 * under it.
 *
 * Not a dialogue and not a panel — the page beneath stays where it is and
 * simply recedes. What is typed is matched in the order a reader would look:
 * the chapters of the book in hand, then the words inside it, then the rest of
 * the library, then the few things the application itself can do.
 *
 * Both halves are the control vocabulary now. The line typed into is a Field —
 * it was a line of type with a rule under it, which is what a heading looks
 * like — and every match is a Row, so a whole line fills under the pointer and
 * is plainly one target rather than a title with a word beside it. DESIGN
 * §6b. The keys are unchanged: the arrows walk the matches without moving the
 * focus off the field, Return follows the one in hand, Escape puts the line
 * down. */

import { useCallback, useEffect, useMemo, useRef, useState, type ReactNode } from "react";
import { onCommand, useShell } from "../App";
import { useLang } from "../hooks/useLang";
import { api } from "../lib/ipc";
import { jumpTo } from "../lib/jump";
import { STOCKS } from "../types";
import type { BookManifest, Bookmark, BookSummary, Highlight, SearchHit } from "../types";
import { Quotations, type QuotationChapter } from "./Quotations";
import { Field, Row } from "./ui";
import "../styles/colophon.css";

/** Shortest query worth sending to the engine's index. */
const SEARCH_FLOOR = 2;
/** Long enough that a fast typist sends one query, not six. */
const SEARCH_WAIT = 140;
/** Beyond this the reader should type more, not scroll further. */
const ROW_LIMIT = 40;

/** The engine delimits a match inside an excerpt with these. */
const HIT_OPEN = "\u0002";
const HIT_CLOSE = "\u0003";

interface Row {
  key: string;
  words: string;
  aside: string;
  excerpt: string | null;
  run: () => void;
}

const clean = (text: string) => text.replace(/[\u0002\u0003]/g, "");

/** The reader's own query, so the vermilion is theirs. */
function marked(excerpt: string): ReactNode[] {
  const parts: ReactNode[] = [];
  let rest = excerpt;
  let n = 0;
  while (rest.length > 0) {
    const start = rest.indexOf(HIT_OPEN);
    if (start < 0) {
      parts.push(clean(rest));
      break;
    }
    if (start > 0) parts.push(clean(rest.slice(0, start)));
    const after = rest.slice(start + HIT_OPEN.length);
    const end = after.indexOf(HIT_CLOSE);
    const hit = end < 0 ? after : after.slice(0, end);
    parts.push(
      <mark className="palette__hit" key={`hit-${n++}`}>
        {clean(hit)}
      </mark>,
    );
    if (end < 0) break;
    rest = after.slice(end + HIT_CLOSE.length);
  }
  return parts;
}

function shareBefore(lengths: readonly number[], chapter: number, offset: number): number {
  const total = lengths.reduce((sum, n) => sum + n, 0);
  if (total <= 0) return 0;
  let before = 0;
  for (let i = 0; i < chapter && i < lengths.length; i++) before += lengths[i] ?? 0;
  const span = lengths[chapter] ?? 0;
  return Math.max(0, Math.min(1, (before + Math.min(offset, span)) / total));
}

/** What the line was opened to look for. `contents` narrows it to the chapters
 * of the book in hand, because that is what the word Contents means. */
type Scope = "all" | "contents";

export function Palette() {
  const { view, go, settings, update } = useShell();
  const { t } = useLang();
  const [open, setOpen] = useState(false);
  const [scope, setScope] = useState<Scope>("all");
  const [reading, setReading] = useState<string | null>(null);
  const [query, setQuery] = useState("");
  const [at, setAt] = useState(0);
  const [books, setBooks] = useState<BookSummary[]>([]);
  const [manifest, setManifest] = useState<BookManifest | null>(null);
  const [kept, setKept] = useState<Bookmark[]>([]);
  const [hits, setHits] = useState<SearchHit[]>([]);
  const field = useRef<HTMLInputElement | null>(null);

  const bookId = "bookId" in view ? view.bookId : null;
  const wanted = open || reading !== null;

  const show = useCallback((next: Scope) => {
    setQuery("");
    setAt(0);
    setScope(next);
    setReading(null);
    setOpen(true);
  }, []);

  // Cmd-K is taken in the capture phase: the reading page also answers to a
  // bare "k" and must not turn a page on the way past.
  useEffect(() => {
    const onKey = (event: KeyboardEvent) => {
      if (!(event.metaKey || event.ctrlKey) || event.key.toLowerCase() !== "k") return;
      event.preventDefault();
      event.stopPropagation();
      setQuery("");
      setAt(0);
      setScope("all");
      setReading(null);
      setOpen((was) => !was);
    };
    window.addEventListener("keydown", onKey, { capture: true });
    return () => window.removeEventListener("keydown", onKey, { capture: true });
  }, []);

  /* The words at the foot of the reading page, and the menu items that mirror
   * them. Contents and Marks are not searches — they are two places in the
   * book — but they land in the same line of type, because a reader who has
   * opened it can then type. */
  useEffect(
    () =>
      onCommand((command) => {
        if (command === "find") show("all");
        else if (command === "contents") show("contents");
        else if (command === "marks" && bookId) {
          setOpen(false);
          setReading(bookId);
        }
      }),
    [show, bookId],
  );

  useEffect(() => {
    if (!open) return;
    let live = true;
    void api()
      .then((engine) => engine.libraryList())
      .then((list) => live && setBooks(list))
      .catch(() => live && setBooks([]));
    return () => {
      live = false;
    };
  }, [open]);

  useEffect(() => {
    if (!wanted || !bookId) {
      setManifest(null);
      return;
    }
    let live = true;
    void api()
      .then((engine) => engine.openBook(bookId))
      .then((opened) => live && setManifest(opened))
      .catch(() => live && setManifest(null));
    return () => {
      live = false;
    };
  }, [wanted, bookId]);

  // Places kept in the book in hand. A bookmark is not a mark and does not
  // belong with the quotations; it belongs here, where it can be walked to.
  useEffect(() => {
    if (!open || !bookId) {
      setKept([]);
      return;
    }
    let live = true;
    void api()
      .then((engine) => engine.bookmarks(bookId))
      .then((list) => live && setKept(list))
      .catch(() => live && setKept([]));
    return () => {
      live = false;
    };
  }, [open, bookId]);

  useEffect(() => {
    const needle = query.trim();
    if (!open || scope === "contents" || needle.length < SEARCH_FLOOR) {
      setHits([]);
      return;
    }
    let live = true;
    const timer = window.setTimeout(() => {
      void api()
        .then((engine) => engine.search(needle, bookId))
        .then((found) => live && setHits(found))
        .catch(() => live && setHits([]));
    }, SEARCH_WAIT);
    return () => {
      live = false;
      window.clearTimeout(timer);
    };
  }, [open, scope, query, bookId]);

  const dismiss = useCallback(() => {
    setOpen(false);
    setQuery("");
    setAt(0);
    setScope("all");
  }, []);

  // The engine keeps the reader's place, so a jump is written there first and
  // the page is asked for afterwards — which is what carries a book that is
  // not open yet. A book already open is told directly, since asking for a
  // view it is already showing changes nothing.
  const goToPlace = useCallback(
    (id: string, chapter: number, offset: number) => {
      dismiss();
      setReading(null);
      jumpTo({ bookId: id, chapter, offset });
      const lengths = manifest?.id === id ? manifest.chapter_lengths : [];
      void api()
        .then((engine) =>
          engine.setProgress(id, {
            chapter,
            offset,
            percent: shareBefore(lengths, chapter, offset),
            updated_at: Math.round(Date.now() / 1000),
          }),
        )
        .catch(() => undefined)
        .then(() => go({ kind: "reader", bookId: id }));
    },
    [dismiss, go, manifest],
  );

  const rows = useMemo<Row[]>(() => {
    const needle = query.trim().toLowerCase();
    const has = (text: string) => needle.length === 0 || text.toLowerCase().includes(needle);

    const chapters: Row[] =
      bookId && manifest
        ? manifest.chapter_titles.flatMap((title, index) => {
            const words = title ?? t("book.chapterNumber", { number: index + 1 });
            if (!has(words)) return [];
            return [
              {
                key: `chapter-${index}`,
                words,
                aside: t("palette.kind.chapter"),
                excerpt: null,
                run: () => goToPlace(bookId, index, 0),
              },
            ];
          })
        : [];

    if (scope === "contents" && chapters.length > 0) return chapters.slice(0, ROW_LIMIT);

    const places: Row[] = bookId
      ? kept.flatMap((bookmark) => {
          const words =
            bookmark.label.trim() ||
            t("book.chapterNumber", { number: bookmark.chapter + 1 });
          if (!has(words)) return [];
          return [
            {
              key: `bookmark-${bookmark.id}`,
              words,
              aside: t("palette.kind.placeKept"),
              excerpt: null,
              run: () => goToPlace(bookId, bookmark.chapter, bookmark.offset),
            },
          ];
        })
      : [];

    const found: Row[] = hits.map((hit, index) => ({
      key: `hit-${index}`,
      words: hit.chapter_title ?? hit.book_title,
      aside: hit.book_title,
      excerpt: hit.excerpt,
      run: () => goToPlace(hit.book_id, hit.chapter, 0),
    }));

    const library: Row[] = books
      .filter(
        (book) =>
          book.id !== bookId && (has(book.title) || book.authors.some((name) => has(name))),
      )
      .map((book) => ({
        key: `book-${book.id}`,
        words: book.title,
        aside: book.authors.join(", "),
        excerpt: null,
        run: () => {
          dismiss();
          go({ kind: "reader", bookId: book.id });
        },
      }));

    const commands: Row[] = [];
    const command = (words: string, aside: string, run: () => void) => {
      if (has(words) || (aside.length > 0 && has(aside))) {
        commands.push({ key: `command-${words}`, words, aside, excerpt: null, run });
      }
    };

    command(t("settings.title"), "", () => {
      dismiss();
      go({ kind: "settings", bookId });
    });
    command(t("palette.command.log"), "", () => {
      dismiss();
      go({ kind: "log", bookId });
    });
    command(t("catalogue.title"), "", () => {
      dismiss();
      go({ kind: "catalogue" });
    });
    command(t("palette.command.colophon"), "", () => {
      dismiss();
      go({ kind: "colophon", bookId });
    });
    if (bookId) {
      command(t("quotations.title"), "", () => {
        dismiss();
        setReading(bookId);
      });
    }
    if (view.kind !== "index") {
      command(t("palette.command.index"), "", () => {
        dismiss();
        go({ kind: "index" });
      });
    }
    /* Every paper by name, so a reader who knows the one they want does not
     * have to walk the settings screen to reach it. The names stand as the
     * catalogue sets them rather than being lowercased into the run of
     * commands: a language that capitalises its nouns does not stop doing so
     * because a list around it is set in lower case. */
    for (const stock of STOCKS) {
      command(
        t(`stock.${stock.key}`),
        stock.key === settings.stock ? t("palette.stockInUse") : t("palette.stock"),
        () => {
          update({ stock: stock.key });
          dismiss();
        },
      );
    }

    return [...chapters, ...places, ...found, ...library, ...commands].slice(0, ROW_LIMIT);
  }, [
    scope,
    query,
    bookId,
    manifest,
    kept,
    hits,
    books,
    view.kind,
    settings.stock,
    dismiss,
    go,
    update,
    goToPlace,
    t,
  ]);

  const active = rows.length === 0 ? -1 : Math.min(at, rows.length - 1);

  useEffect(() => {
    if (!open || active < 0) return;
    document.getElementById(`palette-row-${active}`)?.scrollIntoView({ block: "nearest" });
  }, [open, active]);

  useEffect(() => {
    if (open) field.current?.focus();
  }, [open]);

  const chapters = useMemo<QuotationChapter[]>(
    () =>
      manifest
        ? manifest.chapter_titles.map((title, index) => ({
            title,
            length: manifest.chapter_lengths[index] ?? 0,
          }))
        : [],
    [manifest],
  );

  if (reading) {
    return (
      <Quotations
        bookId={reading}
        chapters={chapters}
        onOpen={(mark: Highlight) => goToPlace(mark.book_id, mark.chapter, mark.start)}
        onClose={() => setReading(null)}
      />
    );
  }

  if (!open) return null;

  return (
    <div
      className="palette"
      onPointerDown={(event) => {
        if (event.target === event.currentTarget) dismiss();
      }}
    >
      <Field
        ref={field}
        className="palette__find"
        type="text"
        value={query}
        spellCheck={false}
        autoComplete="off"
        placeholder={scope === "contents" ? t("contents.name") : t("palette.find")}
        aria-label={scope === "contents" ? t("palette.findChapter") : t("palette.find")}
        role="combobox"
        aria-expanded={rows.length > 0}
        aria-controls="palette-rows"
        aria-activedescendant={active >= 0 ? `palette-row-${active}` : undefined}
        onChange={(event) => {
          setQuery(event.target.value);
          setAt(0);
        }}
        onKeyDown={(event) => {
          if (event.key === "ArrowDown") {
            event.preventDefault();
            setAt(Math.min(rows.length - 1, active + 1));
          } else if (event.key === "ArrowUp") {
            event.preventDefault();
            setAt(Math.max(0, active - 1));
          } else if (event.key === "Enter") {
            event.preventDefault();
            rows[active]?.run();
          } else if (event.key === "Escape") {
            event.preventDefault();
            dismiss();
          }
        }}
      />

      {rows.length > 0 && (
        <div
          id="palette-rows"
          className="palette__rows"
          role="listbox"
          aria-label={t("palette.matches")}
        >
          {rows.map((row, index) => (
            <Row
              key={row.key}
              id={`palette-row-${index}`}
              className="palette__row"
              role="option"
              aria-selected={index === active}
              selected={index === active}
              label={row.words}
              title={row.words}
              /* An index names a kind once and lets the run stand under it.
               * Repeating CHAPTER down eleven rows is noise. */
              value={
                row.aside.length > 0 && row.aside !== rows[index - 1]?.aside ? (
                  <span className="furniture">{row.aside}</span>
                ) : undefined
              }
              note={
                row.excerpt === null ? undefined : (
                  <span className="palette__excerpt">{marked(row.excerpt)}</span>
                )
              }
              onSelect={row.run}
              onMouseEnter={() => setAt(index)}
              /* The keyboard stays in the field: a match is pressed with the
               * pointer without the field losing what was typed into it. */
              onPointerDown={(event) => event.preventDefault()}
            />
          ))}
        </div>
      )}
    </div>
  );
}
