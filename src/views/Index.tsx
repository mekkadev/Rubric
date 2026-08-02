/* The library: a typeset index, one line of type per book.
 *
 * At the head are the doors — the four places in the application that are not a
 * book. They are words, they are always drawn, and they are the reason a reader
 * who knows no keyboard shortcut can still reach the settings.
 *
 * The list itself behaves like an index rather than a list of files: it narrows
 * as the reader types, it takes headings from the order it is in, and the
 * right-hand columns carry the furniture — the format, the length, the place
 * reached. Several entries can be chosen at once, and removing them asks first,
 * naming what will go.
 *
 * A shell that routes the doors itself passes `onDoor`. Without one the index
 * shows the other pages in place, so the doors work whatever the shell knows.
 * The settings are the exception, because they are not a page: they are a sheet
 * laid over whatever is in front, and the shell is what lays it. */

import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { useShell } from "../App";
import { api } from "../lib/ipc";
import type { BookSummary } from "../types";
import { Entry } from "../components/Entry";
import { Import, messageFrom, useImport, type PendingImport } from "../components/Import";
import { Quotations, type QuotationChapter } from "../components/Quotations";
import { Catalogue } from "./Catalogue";
import { Log } from "./Log";
import "../styles/index.css";

type Order = "added" | "read" | "author" | "title";

const ORDERS: readonly { key: Order; words: string }[] = [
  { key: "added", words: "recently added" },
  { key: "read", words: "recently read" },
  { key: "author", words: "author" },
  { key: "title", words: "title" },
];

/** The places that are not a book. */
export type Door = "settings" | "log" | "catalogues" | "quotations";

const DOORS: readonly { key: Door; words: string }[] = [
  { key: "settings", words: "Settings" },
  { key: "log", words: "Reading log" },
  { key: "catalogues", words: "Catalogues" },
  { key: "quotations", words: "Quotations" },
];

export interface IndexProps {
  /** Where the doors lead, for a shell that owns navigation. */
  onDoor?: (door: Door) => void;
}

const collator = new Intl.Collator(undefined, { sensitivity: "base", numeric: true });
const month = new Intl.DateTimeFormat(undefined, { month: "long", year: "numeric" });

function inOrder(books: BookSummary[], order: Order): BookSummary[] {
  const list = [...books];
  switch (order) {
    case "added":
      return list.sort((a, b) => b.added_at - a.added_at);
    case "read":
      return list.sort(
        (a, b) =>
          (b.progress?.updated_at ?? 0) - (a.progress?.updated_at ?? 0) || b.added_at - a.added_at,
      );
    case "author":
      return list.sort(
        (a, b) =>
          collator.compare(a.authors[0] ?? "", b.authors[0] ?? "") ||
          collator.compare(a.title, b.title),
      );
    case "title":
      return list.sort((a, b) => collator.compare(a.title, b.title));
  }
}

/** Accents off and case flattened, so a search for "onegin" finds "Онегин"'s
 * neighbours and "Bronte" finds "Brontë". */
function fold(text: string): string {
  return text
    .normalize("NFD")
    .replace(/\p{Diacritic}/gu, "")
    .toLowerCase();
}

function matches(book: BookSummary, needle: string): boolean {
  if (needle === "") return true;
  return (
    fold(book.title).includes(needle) ||
    book.authors.some((author) => fold(author).includes(needle))
  );
}

/** The heading a book falls under, or null when the order has no headings:
 * recency of reading and alphabetical title are runs, not groups. */
function heading(book: BookSummary, order: Order): string | null {
  if (order === "author") return book.authors[0]?.trim() || "no author named";
  if (order === "added") return month.format(new Date(book.added_at * 1000));
  return null;
}

/** The removal question, naming what will go. */
function question(titles: string[]): string {
  const first = titles[0] ?? "";
  const second = titles[1] ?? "";
  const named =
    titles.length === 1
      ? `“${first}”`
      : titles.length === 2
        ? `“${first}” and “${second}”`
        : `“${first}”, “${second}” and ${titles.length - 2} more`;
  const them = titles.length === 1 ? "it" : "them";
  return `Remove ${named} from the library? The marks and the place kept in ${them} go too.`;
}

type Row =
  | { key: string; kind: "pending"; pending: PendingImport }
  | { key: string; kind: "group"; words: string }
  | { key: string; kind: "book"; book: BookSummary };

const domId = (key: string) => `entry-${key}`;

export function Index({ onDoor }: IndexProps) {
  const { go } = useShell();
  const [books, setBooks] = useState<BookSummary[]>([]);
  const [loaded, setLoaded] = useState(false);
  const [order, setOrder] = useState<Order>("added");
  const [filter, setFilter] = useState("");
  /** Book ids chosen for removal. A row key is a book's id, so these are keys. */
  const [chosen, setChosen] = useState<string[]>([]);
  const [cursor, setCursor] = useState<string | null>(null);
  const [anchor, setAnchor] = useState<string | null>(null);
  const [asking, setAsking] = useState(false);
  const [hovered, setHovered] = useState<string | null>(null);
  const [covers, setCovers] = useState<Record<string, string>>({});
  const [notice, setNotice] = useState("");
  const [room, setRoom] = useState<Door | null>(null);
  const asked = useRef<Set<string>>(new Set());
  const field = useRef<HTMLInputElement | null>(null);
  const mounted = useRef(true);

  useEffect(() => {
    mounted.current = true;
    return () => {
      mounted.current = false;
    };
  }, []);

  const load = useCallback(() => {
    api()
      .then((engine) => engine.libraryList())
      .then((list) => {
        if (!mounted.current) return;
        setBooks(list);
        setLoaded(true);
      })
      .catch((reason: unknown) => {
        if (!mounted.current) return;
        setNotice(messageFrom(reason));
        setLoaded(true);
      });
  }, []);

  useEffect(() => load(), [load]);

  // The engine returns the existing entry when a book is imported twice, so an
  // arrival replaces rather than duplicates.
  const keep = useCallback((book: BookSummary) => {
    setBooks((list) => [book, ...list.filter((held) => held.id !== book.id)]);
  }, []);

  const desk = useImport(keep);

  const needle = useMemo(() => fold(filter.trim()), [filter]);

  const visible = useMemo(
    () => inOrder(books.filter((book) => matches(book, needle)), order),
    [books, needle, order],
  );

  const rows = useMemo<Row[]>(() => {
    const list: Row[] = desk.pending.map((pending) => ({
      key: pending.key,
      kind: "pending" as const,
      pending,
    }));
    // Headings earn their line only when there is more than one book to head.
    const grouped = visible.length > 1;
    let last: string | null = null;
    for (const book of visible) {
      const words = grouped ? heading(book, order) : null;
      if (words !== null && words !== last) {
        list.push({ key: `group-${words}`, kind: "group", words });
        last = words;
      }
      list.push({ key: book.id, kind: "book", book });
    }
    return list;
  }, [desk.pending, visible, order]);

  /** Every row the keyboard stops on: the headings are read, not visited. */
  const stops = useMemo(() => rows.filter((row) => row.kind !== "group"), [rows]);
  const bookKeys = useMemo(
    () => rows.flatMap((row) => (row.kind === "book" ? [row.key] : [])),
    [rows],
  );

  // A book narrowed out of sight must not stay chosen: the reader cannot see
  // it, and the removal question would name something not on the page.
  useEffect(() => {
    setChosen((held) => {
      const kept = held.filter((id) => visible.some((book) => book.id === id));
      return kept.length === held.length ? held : kept;
    });
  }, [visible]);

  const chosenBooks = useMemo(
    () => visible.filter((book) => chosen.includes(book.id)),
    [visible, chosen],
  );

  const revealed = hovered ?? cursor;

  const wantCover = useCallback((book: BookSummary) => {
    if (!book.has_cover || asked.current.has(book.id)) return;
    asked.current.add(book.id);
    api()
      .then((engine) => engine.coverUrl(book.id))
      .then((url) => {
        if (url) setCovers((held) => ({ ...held, [book.id]: url }));
      })
      .catch(() => undefined);
  }, []);

  useEffect(() => {
    const row = rows.find((candidate) => candidate.key === revealed);
    if (row?.kind === "book") wantCover(row.book);
  }, [revealed, rows, wantCover]);

  useEffect(() => {
    if (!cursor) return;
    document.getElementById(domId(cursor))?.scrollIntoView({ block: "nearest" });
  }, [cursor]);

  const open = useCallback((id: string) => go({ kind: "reader", bookId: id }), [go]);

  const extendTo = useCallback(
    (key: string) => {
      const from = bookKeys.indexOf(anchor ?? key);
      const to = bookKeys.indexOf(key);
      if (from < 0 || to < 0) return;
      const [lo, hi] = from <= to ? [from, to] : [to, from];
      setChosen(bookKeys.slice(lo, hi + 1));
    },
    [anchor, bookKeys],
  );

  const choose = useCallback(
    (key: string, mods: { shift: boolean; meta: boolean }) => {
      setAsking(false);
      setCursor(key);
      if (mods.meta) {
        setAnchor(key);
        setChosen((held) => (held.includes(key) ? held.filter((id) => id !== key) : [...held, key]));
        return;
      }
      if (mods.shift) {
        extendTo(key);
        return;
      }
      setAnchor(key);
      setChosen([]);
      open(key);
    },
    [extendTo, open],
  );

  const removeChosen = useCallback(() => {
    const doomed = chosenBooks.map((book) => book.id);
    if (doomed.length === 0) return;
    setAsking(false);
    setChosen([]);
    void api()
      .then(async (engine) => {
        for (const id of doomed) {
          try {
            await engine.removeBook(id);
            setBooks((list) => list.filter((book) => book.id !== id));
            setCursor((now) => (now === id ? null : now));
          } catch (reason: unknown) {
            setNotice(messageFrom(reason));
          }
        }
      })
      .catch((reason: unknown) => setNotice(messageFrom(reason)));
  }, [chosenBooks]);

  /** The book whose marks the quotations door leads to: the one last read, or
   * failing that the one most recently added. */
  const marked = useMemo(() => {
    const read = books
      .filter((book) => book.progress)
      .sort((a, b) => (b.progress?.updated_at ?? 0) - (a.progress?.updated_at ?? 0));
    return read[0] ?? [...books].sort((a, b) => b.added_at - a.added_at)[0] ?? null;
  }, [books]);

  const enter = useCallback(
    (door: Door) => {
      if (onDoor) {
        onDoor(door);
        return;
      }
      /* The settings are no longer a room. They are a sheet laid on whatever is
       * in front, and what is in front here is the library, which is exactly
       * what a reader setting the type wants to still be able to see. Hosting
       * them in place, as the other three doors are hosted, put a sheet down
       * the right-hand third of the window and took the library away behind
       * it — a sheet laid on nothing. The shell lays it instead. DESIGN §6. */
      if (door === "settings") {
        setNotice("");
        go({ kind: "settings", bookId: null });
        return;
      }
      if (door === "quotations" && !marked) {
        setNotice("No book has been opened yet, so nothing is marked.");
        return;
      }
      setNotice("");
      setRoom(door);
    },
    [onDoor, marked, go],
  );

  const leaveRoom = useCallback(() => {
    setRoom(null);
    // A catalogue can have added books while it was in front.
    load();
  }, [load]);

  useEffect(() => {
    const onKey = (event: KeyboardEvent) => {
      // A room is in front and owns the keyboard while it is.
      if (room !== null) return;
      const target = event.target;
      if (target instanceof HTMLInputElement || target instanceof HTMLTextAreaElement) {
        if (event.key === "Escape" && target === field.current) {
          setFilter("");
          target.blur();
        }
        return;
      }
      if (event.metaKey || event.ctrlKey || event.altKey) return;
      // A focused word is already being pressed by the browser; the list must
      // not act on the same keystroke as well.
      if (target instanceof HTMLButtonElement && (event.key === "Enter" || event.key === " ")) {
        return;
      }

      const at = stops.findIndex((row) => row.key === cursor);
      const current = at < 0 ? undefined : stops[at];

      if (event.key === "ArrowDown" || event.key === "ArrowUp") {
        if (stops.length === 0) return;
        event.preventDefault();
        const step = event.key === "ArrowDown" ? 1 : -1;
        const next =
          at < 0
            ? step > 0
              ? 0
              : stops.length - 1
            : Math.min(stops.length - 1, Math.max(0, at + step));
        const row = stops[next];
        if (!row) return;
        setCursor(row.key);
        setAsking(false);
        if (event.shiftKey && row.kind === "book") extendTo(row.key);
        else setAnchor(row.key);
        return;
      }

      if (event.key === "Enter") {
        if (!current) return;
        event.preventDefault();
        if (current.kind === "book") open(current.book.id);
        else if (current.pending.failed) desk.retry(current.key);
        return;
      }

      if (event.key === "Backspace" || event.key === "Delete") {
        event.preventDefault();
        if (current?.kind === "pending") {
          desk.dismiss(current.key);
          return;
        }
        if (chosen.length > 0) {
          setAsking(true);
          return;
        }
        if (current?.kind === "book") {
          setChosen([current.book.id]);
          setAsking(true);
        }
        return;
      }

      if (event.key === "Escape") {
        if (asking) setAsking(false);
        else if (chosen.length > 0) setChosen([]);
        else setCursor(null);
        return;
      }

      if (event.key === " ") {
        if (current?.kind !== "book") return;
        event.preventDefault();
        setAnchor(current.key);
        setChosen((held) =>
          held.includes(current.key) ? held.filter((id) => id !== current.key) : [...held, current.key],
        );
        return;
      }

      // Anything else printable goes where typing belongs: into the line that
      // narrows the list.
      if (event.key.length === 1 && event.key !== " " && field.current) {
        event.preventDefault();
        field.current.focus();
        setFilter((now) => now + event.key);
      }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [room, stops, cursor, chosen, asking, open, extendTo, desk]);

  /* No settings room: the sheet is laid over this page rather than in place of
   * it, and `enter` sends that door to the shell. The three below are pages,
   * and a page does replace what it is entered from. */
  if (room === "catalogues") return <Catalogue onLeave={leaveRoom} />;
  if (room === "log") return <Log onClose={leaveRoom} />;
  if (room === "quotations" && marked) {
    return (
      <Marks
        book={marked}
        onClose={leaveRoom}
        onOpen={() => {
          setRoom(null);
          open(marked.id);
        }}
      />
    );
  }

  const narrowing = needle !== "" && books.length > 0;

  return (
    <main className="index">
      <div className="index-head">
        <span className="furniture">the library</span>
        {books.length > 0 && (
          <span className="furniture tnum">
            {narrowing
              ? `${visible.length} of ${books.length} books`
              : books.length === 1
                ? "1 book"
                : `${books.length} books`}
          </span>
        )}
      </div>

      <nav className="index-doors" aria-label="The rest of Rubric">
        {DOORS.map((door) => (
          <button
            key={door.key}
            type="button"
            className="index-door"
            onClick={() => enter(door.key)}
          >
            {door.words}
          </button>
        ))}
      </nav>

      <Import desk={desk} />

      {notice && <p className="index-notice">{notice}</p>}

      {books.length > 1 && (
        <input
          ref={field}
          className="index-filter"
          type="text"
          value={filter}
          onChange={(event) => setFilter(event.target.value)}
          placeholder="Narrow the list by title or author"
          aria-label="Narrow the list by title or author"
          spellCheck={false}
          autoComplete="off"
        />
      )}

      {books.length > 1 && (
        <div className="index-sort">
          <span className="furniture index-sort-label">in order of</span>
          {ORDERS.map((choice) => (
            <button
              key={choice.key}
              type="button"
              className="furniture index-sort-word"
              data-current={choice.key === order || undefined}
              aria-pressed={choice.key === order}
              onClick={() => setOrder(choice.key)}
            >
              {choice.words}
            </button>
          ))}
        </div>
      )}

      {loaded && books.length === 0 && rows.length === 0 && (
        <p className="index-empty">Nothing here yet. Drop an EPUB anywhere on this page.</p>
      )}

      {loaded && books.length > 0 && visible.length === 0 && (
        <p className="index-empty">No book here answers to “{filter.trim()}”.</p>
      )}

      {rows.length > 0 && (
        <ol
          className="index-list"
          role="listbox"
          aria-label="The library"
          aria-multiselectable
          tabIndex={0}
          aria-activedescendant={cursor ? domId(cursor) : undefined}
        >
          {rows.map((row) =>
            row.kind === "group" ? (
              <li key={row.key} className="index-group furniture" role="presentation">
                {row.words}
              </li>
            ) : row.kind === "book" ? (
              <Entry
                key={row.key}
                domId={domId(row.key)}
                title={row.book.title}
                authors={row.book.authors}
                format={row.book.format}
                chars={row.book.char_count}
                percent={row.book.progress?.percent ?? null}
                state={{ kind: "ready" }}
                chosen={chosen.includes(row.key)}
                current={cursor === row.key}
                cover={revealed === row.key ? covers[row.book.id] ?? null : null}
                onChoose={(mods) => choose(row.key, mods)}
                onHover={(over) => setHovered(over ? row.key : null)}
              />
            ) : (
              <Entry
                key={row.key}
                domId={domId(row.key)}
                title={row.pending.title}
                authors={[]}
                percent={null}
                state={
                  row.pending.failed
                    ? { kind: "failed", words: row.pending.words, address: row.pending.source }
                    : { kind: "working", words: row.pending.words }
                }
                chosen={false}
                current={cursor === row.key}
                cover={null}
                onChoose={() => setCursor(row.key)}
                onHover={(over) => setHovered(over ? row.key : null)}
                onRetry={() => desk.retry(row.key)}
                onDismiss={() => desk.dismiss(row.key)}
              />
            ),
          )}
        </ol>
      )}

      {books.length > 0 && (
        <div className="index-foot">
          {asking ? (
            <>
              <span className="index-question">
                {question(chosenBooks.map((book) => book.title))}
              </span>
              <button type="button" className="furniture index-word" onClick={removeChosen}>
                remove
              </button>
              <button
                type="button"
                className="furniture index-word"
                onClick={() => setAsking(false)}
              >
                keep
              </button>
            </>
          ) : chosen.length > 0 ? (
            <>
              <span className="furniture tnum">
                {chosen.length === 1 ? "1 book chosen" : `${chosen.length} books chosen`}
              </span>
              <button
                type="button"
                className="furniture index-word"
                onClick={() => setAsking(true)}
              >
                remove
              </button>
              <button
                type="button"
                className="furniture index-word"
                onClick={() => setChosen([])}
              >
                choose none
              </button>
            </>
          ) : (
            <span className="index-hint">
              Click a book to read it. Hold command to choose several, or shift for a run, and they
              can be removed together.
            </span>
          )}
        </div>
      )}
    </main>
  );
}

/* ---- The rooms the index hosts when no shell claims them ---------------- */

/** The marks in a book, reached from the index rather than from the book. */
function Marks({
  book,
  onOpen,
  onClose,
}: {
  book: BookSummary;
  onOpen: () => void;
  onClose: () => void;
}) {
  const [chapters, setChapters] = useState<QuotationChapter[]>([]);

  useEffect(() => {
    let live = true;
    void api()
      .then((engine) => engine.openBook(book.id))
      .then((manifest) => {
        if (!live) return;
        setChapters(
          manifest.chapter_titles.map((title, at) => ({
            title,
            length: manifest.chapter_lengths[at] ?? 0,
          })),
        );
      })
      .catch(() => undefined);
    return () => {
      live = false;
    };
  }, [book.id]);

  return (
    <Quotations bookId={book.id} chapters={chapters} onOpen={onOpen} onClose={onClose} />
  );
}
