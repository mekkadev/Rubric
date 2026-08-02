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
 * laid over whatever is in front, and the shell is what lays it.
 *
 * A book that has been read aloud says so under its own line, in the furniture
 * the rest of the apparatus is set in: how long the audiobook runs, or how far
 * a rendering still under way has got. It is the same second line a publisher's
 * catalogue gives an entry for its binding and its price, and the control at
 * the end of the line is the way into the studio for that book.
 *
 * Everything on this page that can be pressed is now drawn as an object that
 * can be pressed (DESIGN §6b): the four doors are buttons, the order is a set
 * of chips with the one in hand filled, the address takes a button beside it,
 * and each book is a row that fills its whole width under the pointer. Nothing
 * here is a bare word in ink any more — that was tested for three versions and
 * a reader could not tell what was pressable. */

import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { useShell } from "../App";
import { api, type Api } from "../lib/ipc";
import type { BookSummary, NarrationStatus } from "../types";
import { Button, Choice, Search } from "../components/ui";
import { Entry } from "../components/Entry";
import { Import, messageFrom, useImport, type PendingImport } from "../components/Import";
import { Quotations, type QuotationChapter } from "../components/Quotations";
import { Catalogue } from "./Catalogue";
import { Log } from "./Log";
import "../styles/index.css";

type Order = "added" | "read" | "author" | "title";

const ORDERS: readonly { value: Order; label: string }[] = [
  { value: "added", label: "recently added" },
  { value: "read", label: "recently read" },
  { value: "author", label: "author" },
  { value: "title", label: "title" },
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

/* ---- What a book has been read aloud into ------------------------------- */

/** How often a rendering still under way is asked where it has got to. Only
 * the books actually rendering are asked, and only while any of them is: a
 * library sitting still asks nothing at all. */
const NARRATION_POLL = 4_000;

const UNFINISHED: readonly NarrationStatus["state"][] = ["queued", "rendering"];

const busy = (status: NarrationStatus) => UNFINISHED.includes(status.state);

/** The audiobook's length, said the way a duration is said everywhere else in
 * the product: whole units, no decimals, no colons. */
function running(seconds: number): string {
  const whole = Math.max(0, Math.round(seconds));
  if (whole < 60) return "under a minute";
  const minutes = Math.round(whole / 60);
  if (minutes < 60) return minutes === 1 ? "1 minute" : `${minutes} minutes`;
  const hours = Math.floor(minutes / 60);
  const rest = minutes % 60;
  const hoursWords = hours === 1 ? "1 hour" : `${hours} hours`;
  if (rest === 0) return hoursWords;
  return `${hoursWords} ${rest === 1 ? "1 minute" : `${rest} minutes`}`;
}

/** What a book's narration has come to, in one line of furniture. Empty for a
 * book nothing has been asked of, which is most of a library. */
function narration(status: NarrationStatus | undefined): string {
  if (!status) return "";
  switch (status.state) {
    case "ready":
      return `${running(status.seconds)} read aloud`;
    case "rendering":
      return `being read aloud, chapter ${status.done + 1} of ${Math.max(1, status.total)}`;
    case "queued":
      return "waiting to be read aloud";
    case "failed":
      // The sentence itself is in the studio, where there is room to set it and
      // a word to try again beside it.
      return "the reading aloud stopped";
    case "none":
      return "";
  }
}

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
  /** What each book has been read aloud into, by book id. */
  const [narrations, setNarrations] = useState<Record<string, NarrationStatus>>({});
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

  /* What each book has been read aloud into. Asked once for the whole library
   * when the list arrives — it is one stored row a book and the answer is what
   * decides whether the entry has a second line at all. A refusal leaves the
   * book with no line, which is what a book with no audiobook has too. */
  useEffect(() => {
    if (books.length === 0) return;
    let live = true;
    const ids = books.map((book) => book.id);
    void api()
      .then((engine) => Promise.all(ids.map((id) => askNarration(engine, id))))
      .then((found) => {
        if (!live) return;
        setNarrations(Object.fromEntries(found.flatMap((one) => (one ? [one] : []))));
      })
      .catch(() => undefined);
    return () => {
      live = false;
    };
  }, [books]);

  const rendering = useMemo(
    () =>
      Object.values(narrations)
        .filter(busy)
        .map((status) => status.book_id),
    [narrations],
  );

  /* A book still being rendered is asked again while it is, and nothing else
   * is. A line that says chapter 5 of 12 for an hour is a lie about work that
   * is still happening, and asking the whole library on a beat to avoid it
   * would be worse. */
  const renderingKey = rendering.join(" ");

  useEffect(() => {
    const ids = renderingKey.split(" ").filter(Boolean);
    if (ids.length === 0) return;
    let live = true;
    const ask = () => {
      void api()
        .then((engine) => Promise.all(ids.map((id) => askNarration(engine, id))))
        .then((found) => {
          if (!live) return;
          setNarrations((held) => ({
            ...held,
            ...Object.fromEntries(found.flatMap((one) => (one ? [one] : []))),
          }));
        })
        .catch(() => undefined);
    };
    const timer = window.setInterval(ask, NARRATION_POLL);
    return () => {
      live = false;
      window.clearInterval(timer);
    };
  }, [renderingKey]);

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
      // A control has already answered this keystroke — a chip moving the
      // choice along, a field clearing itself. The list does not answer it a
      // second time.
      if (event.defaultPrevented) return;
      const target = event.target;
      if (target instanceof HTMLInputElement || target instanceof HTMLTextAreaElement) return;
      if (event.metaKey || event.ctrlKey || event.altKey) return;
      // A focused control is already being pressed by the browser; the list must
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

      {/* The four places in the application that are not a book. They were
        * words on a line, and a word on a line is prose; they are buttons now,
        * at the head of the page where a reader looks first. */}
      <nav className="index-doors" aria-label="The rest of Rubric">
        {DOORS.map((door) => (
          <Button key={door.key} tone="secondary" onClick={() => enter(door.key)}>
            {door.words}
          </Button>
        ))}
      </nav>

      <Import desk={desk} />

      {notice && <p className="index-notice">{notice}</p>}

      {books.length > 1 && (
        <div className="index-tools">
          <Search
            ref={field}
            className="index-filter"
            aria-label="Narrow the list by title or author"
            placeholder="Narrow the list by title or author"
            value={filter}
            spellCheck={false}
            autoComplete="off"
            onChange={(event) => setFilter(event.target.value)}
            onClear={() => {
              setFilter("");
              field.current?.blur();
            }}
          />
          <Choice
            className="index-sort"
            label="In order of"
            showLabel
            value={order}
            options={ORDERS}
            onChange={setOrder}
          />
        </div>
      )}

      {loaded && books.length === 0 && rows.length === 0 && (
        <p className="index-empty">Nothing here yet. Drop an EPUB anywhere on this page.</p>
      )}

      {loaded && books.length > 0 && visible.length === 0 && (
        <p className="index-empty">No book here answers to “{filter.trim()}”.</p>
      )}

      {/* A list of rows, each of them a real target, so no listbox role: an
        * option of a listbox may not hold a control, and every book here holds
        * the way into its own studio. The keyboard still walks the list — the
        * handler above owns the arrows — and the row the keyboard is on says
        * so with `aria-current`. */}
      {rows.length > 0 && (
        <ol className="index-list" aria-label="The library">
          {rows.map((row) =>
            row.kind === "group" ? (
              <li key={row.key} className="index-group furniture">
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
                aside={narration(narrations[row.book.id])}
                onChoose={(mods) => choose(row.key, mods)}
                onHover={(over) => setHovered(over ? row.key : null)}
                onAudiobook={() => go({ kind: "studio", bookId: row.book.id, from: "library" })}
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
              <span className="index-actions">
                {/* Removing is not what this screen exists for, so it is not
                  * the filled control: adding a book is. */}
                <Button tone="secondary" onClick={removeChosen}>
                  Remove
                </Button>
                <Button tone="quiet" onClick={() => setAsking(false)}>
                  Keep
                </Button>
              </span>
            </>
          ) : chosen.length > 0 ? (
            <>
              <span className="furniture tnum">
                {chosen.length === 1 ? "1 book chosen" : `${chosen.length} books chosen`}
              </span>
              <span className="index-actions">
                <Button tone="secondary" onClick={() => setAsking(true)}>
                  Remove
                </Button>
                <Button tone="quiet" onClick={() => setChosen([])}>
                  Choose none
                </Button>
              </span>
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

/** One book's narration, or nothing where the book has none and nothing where
 * the engine would not say. A library of two hundred books asks two hundred
 * times, and every one of them is a single stored row; a refusal is not worth
 * telling the reader about, because a book with no audiobook and a book the
 * engine would not answer for read the same on the page. */
async function askNarration(
  engine: Api,
  id: string,
): Promise<readonly [string, NarrationStatus] | null> {
  try {
    const status = await engine.narrationStatus(id);
    return status.state === "none" ? null : ([id, status] as const);
  } catch {
    return null;
  }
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
