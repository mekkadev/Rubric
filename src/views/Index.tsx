import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { runCommand, useShell } from "../App";
import { useLang, useLangSetting, type Words } from "../hooks/useLang";
import { api, type Api } from "../lib/ipc";
import type { BookSummary, NarrationStatus } from "../types";
import { Button, Choice, Search, Toggle } from "../components/ui";
import { Entry } from "../components/Entry";
import { Hero } from "../components/Hero";
import { Rail, type Errand, type Place } from "../components/Rail";
import { Shelf, stockTokens } from "../components/Shelf";
import {
  Import,
  saidFrom,
  say,
  useImport,
  type PendingImport,
  type Said,
} from "../components/Import";
import { Quotations, type QuotationChapter } from "../components/Quotations";
import { Catalogue } from "./Catalogue";
import { Log } from "./Log";
import "../styles/index.css";

type Order = "added" | "read" | "author" | "title";

const ORDERS: readonly Order[] = ["added", "read", "author", "title"];

type Way = "shelves" | "index";

/** How many covers a shelf holds before the reader should be using the index. */
const SHELF_LIMIT = 16;

/** The places that are not a book. */
export type Door = "settings" | "log" | "catalogues" | "quotations";

export interface IndexProps {
  /** Where the doors lead, for a shell that owns navigation. */
  onDoor?: (door: Door) => void;
}

function inOrder(books: BookSummary[], order: Order, collator: Intl.Collator): BookSummary[] {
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
function heading(w: Words, book: BookSummary, order: Order): string | null {
  if (order === "author") return book.authors[0]?.trim() || w.t("library.noAuthor");
  if (order === "added") return w.month(book.added_at);
  return null;
}

/* Three whole sentences in the catalogue rather than one assembled from
 * clauses: the count changes the shape of the sentence differently in each
 * language. */
function question(w: Words, titles: string[]): string {
  const first = w.quote(titles[0] ?? "");
  const second = w.quote(titles[1] ?? "");
  if (titles.length === 1) return w.t("library.remove.one", { first });
  if (titles.length === 2) return w.t("library.remove.two", { first, second });
  return w.t("library.remove.many", { first, second, count: titles.length - 2 });
}

type Row =
  | { key: string; kind: "pending"; pending: PendingImport }
  | { key: string; kind: "group"; words: string }
  | { key: string; kind: "book"; book: BookSummary };

const domId = (key: string) => `entry-${key}`;

/** How often a rendering still under way is asked where it has got to. Only the
 * books actually rendering are asked, and only while any of them is. */
const NARRATION_POLL = 4_000;

const UNFINISHED: readonly NarrationStatus["state"][] = ["queued", "rendering"];

const busy = (status: NarrationStatus) => UNFINISHED.includes(status.state);

/** What a book's narration has come to, in one line. Empty for a book nothing
 * has been asked of. */
function narration(w: Words, status: NarrationStatus | undefined): string {
  if (!status) return "";
  switch (status.state) {
    case "ready":
      return w.t("library.narration.ready", {
        duration:
          status.seconds < 60 ? w.t("duration.underAMinute") : w.duration(status.seconds),
      });
    case "rendering":
      return w.t("library.narration.rendering", {
        chapter: status.done + 1,
        total: Math.max(1, status.total),
      });
    case "queued":
      return w.t("library.narration.queued");
    case "failed":
      // The engine's own sentence is shown in the studio, not here.
      return w.t("library.narration.failed");
    case "none":
      return "";
  }
}

export function Index({ onDoor }: IndexProps) {
  const { go, settings } = useShell();
  /* Every page of the application does this, so the reader's stored choice is
   * honoured whichever one they arrive at. */
  useLangSetting(settings.lang);
  const words = useLang();
  const { t } = words;
  const [books, setBooks] = useState<BookSummary[]>([]);
  const [loaded, setLoaded] = useState(false);
  const [way, setWay] = useState<Way>("shelves");
  const [heroAt, setHeroAt] = useState(0);
  const [order, setOrder] = useState<Order>("added");
  const [filter, setFilter] = useState("");
  /** Book ids chosen for removal. A row key is a book's id, so these are keys. */
  const [chosen, setChosen] = useState<string[]>([]);
  const [cursor, setCursor] = useState<string | null>(null);
  const [anchor, setAnchor] = useState<string | null>(null);
  const [asking, setAsking] = useState(false);
  const [hovered, setHovered] = useState<string | null>(null);
  const [covers, setCovers] = useState<Record<string, string>>({});
  const [notice, setNotice] = useState<Said | null>(null);
  const [room, setRoom] = useState<Door | null>(null);
  /** What each book has been read aloud into, by book id. */
  const [narrations, setNarrations] = useState<Record<string, NarrationStatus>>({});
  const asked = useRef<Set<string>>(new Set());
  const field = useRef<HTMLInputElement | null>(null);
  const mounted = useRef(true);

  /* The shell's own stock, read out of tokens.css and set on the shell element
   * so every surface inside it inherits slate. A reader who has chosen a stock
   * gets no override at all and the shell inherits theirs from the document. */
  const ground = useMemo(
    () => (settings.stock === "auto" ? stockTokens("slate") : {}),
    [settings.stock],
  );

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
        setNotice(saidFrom(reason));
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

  /* A string, so the effect below depends on the set of ids and not on the
   * array's identity. */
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

  const collator = useMemo(
    () => new Intl.Collator(words.tag, { sensitivity: "base", numeric: true }),
    [words.tag],
  );

  const visible = useMemo(
    () => inOrder(books.filter((book) => matches(book, needle)), order, collator),
    [books, needle, order, collator],
  );

  /** In progress and not finished, the one read last at the head. */
  const readingNow = useMemo(
    () =>
      books
        .filter((book) => book.progress !== null && book.progress.percent < 1)
        .sort((a, b) => (b.progress?.updated_at ?? 0) - (a.progress?.updated_at ?? 0))
        .slice(0, SHELF_LIMIT),
    [books],
  );

  const lately = useMemo(
    () => [...books].sort((a, b) => b.added_at - a.added_at).slice(0, SHELF_LIMIT),
    [books],
  );

  const unopened = useMemo(
    () =>
      books
        .filter((book) => book.progress === null)
        .sort((a, b) => b.added_at - a.added_at)
        .slice(0, SHELF_LIMIT),
    [books],
  );

  /** What the hero cycles through, falling back to the most recent arrival. */
  const inHand = useMemo(
    () => (readingNow.length > 0 ? readingNow : lately.slice(0, 1)),
    [readingNow, lately],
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
      const said = grouped ? heading(words, book, order) : null;
      if (said !== null && said !== last) {
        list.push({ key: `group-${said}`, kind: "group", words: said });
        last = said;
      }
      list.push({ key: book.id, kind: "book", book });
    }
    return list;
  }, [desk.pending, visible, order, words]);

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

  /* Every card on a shelf wants its cover at once. Only books actually on a
   * shelf are asked, which is why the shelves are cut to SHELF_LIMIT. */
  useEffect(() => {
    if (way !== "shelves") return;
    for (const book of [...inHand, ...readingNow, ...lately, ...unopened]) wantCover(book);
  }, [way, inHand, readingNow, lately, unopened, wantCover]);

  /* In the index a cover is a reveal, so only the book under the pointer or the
   * keyboard is asked for. */
  useEffect(() => {
    if (way !== "index") return;
    const row = rows.find((candidate) => candidate.key === revealed);
    if (row?.kind === "book") wantCover(row.book);
  }, [way, revealed, rows, wantCover]);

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
            setNotice(saidFrom(reason));
          }
        }
      })
      .catch((reason: unknown) => setNotice(saidFrom(reason)));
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
      // The settings are a sheet the shell above lays over this page, not a
      // room this page hosts.
      if (door === "settings") {
        setNotice(null);
        go({ kind: "settings", bookId: null });
        return;
      }
      if (door === "quotations" && !marked) {
        setNotice({ key: "library.nothingMarked" });
        return;
      }
      setNotice(null);
      setRoom(door);
    },
    [onDoor, marked, go],
  );

  const leaveRoom = useCallback(() => {
    setRoom(null);
    // A catalogue can have added books while it was in front.
    load();
  }, [load]);

  /** The library is not a room; it is what is left when no room is in front. */
  const goPlace = useCallback(
    (place: Place) => {
      if (place === "library") {
        setNotice(null);
        setRoom(null);
        return;
      }
      enter(place);
    },
    [enter],
  );

  const runErrand = useCallback(
    (errand: Errand) => {
      if (errand === "find") runCommand("find");
      else if (errand === "import") desk.viaPanel();
      else enter("settings");
    },
    [desk, enter],
  );

  useEffect(() => {
    const onKey = (event: KeyboardEvent) => {
      // A room is in front and owns the keyboard while it is.
      if (room !== null) return;
      // The arrows walk a list of lines; the shelves are cards the tab key
      // walks instead.
      if (way !== "index") return;
      // A control has already answered this keystroke.
      if (event.defaultPrevented) return;
      const target = event.target;
      if (target instanceof HTMLInputElement || target instanceof HTMLTextAreaElement) return;
      if (event.metaKey || event.ctrlKey || event.altKey) return;
      // A focused control is already being pressed by the browser.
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

      // Anything else printable goes into the line that narrows the list.
      if (event.key.length === 1 && event.key !== " " && field.current) {
        event.preventDefault();
        field.current.focus();
        setFilter((now) => now + event.key);
      }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [room, way, stops, cursor, chosen, asking, open, extendTo, desk]);

  const narrowing = needle !== "" && books.length > 0;

  const inRoom =
    room === "catalogues" ? (
      <Catalogue onLeave={leaveRoom} />
    ) : room === "log" ? (
      <Log onClose={leaveRoom} />
    ) : room === "quotations" && marked ? (
      <Marks
        book={marked}
        onClose={leaveRoom}
        onOpen={() => {
          setRoom(null);
          open(marked.id);
        }}
      />
    ) : null;

  const at: Place = room === "log" || room === "catalogues" || room === "quotations" ? room : "library";

  /** The lines of a list: books in the order chosen, and books still arriving. */
  const leaves = rows.map((row) =>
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
        aside={narration(words, narrations[row.book.id])}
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
            ? {
                kind: "failed",
                words: say(t, row.pending.words),
                address: row.pending.source,
              }
            : { kind: "working", words: say(t, row.pending.words) }
        }
        chosen={false}
        current={cursor === row.key}
        cover={null}
        onHover={(over) => setHovered(over ? row.key : null)}
        onRetry={() => desk.retry(row.key)}
        onDismiss={() => desk.dismiss(row.key)}
      />
    ),
  );

  return (
    <div className="shell" style={ground}>
      <Rail at={at} onPlace={goPlace} onErrand={runErrand} />

      {inRoom ?? (
        <main className="index">
          <div className="index-head">
            {/* A heading rather than a span dressed as one: this is the only
             * thing on the page that says where the reader is, and heading
             * navigation is how a screen reader asks. `.furniture` styles it
             * as before, so nothing on screen moves. */}
            <h1 className="furniture">{t("library.head")}</h1>
            <span className="index-head__end">
              {books.length > 0 && (
                <span className="furniture tnum">
                  {narrowing
                    ? t("library.countOf", { shown: visible.length, count: books.length })
                    : t("library.count", { count: books.length })}
                </span>
              )}
              {/* Two ways of looking, and two words for them. */}
              <Toggle
                label={t("library.shownAs")}
                words={[t("library.way.shelves"), t("library.way.index")]}
                checked={way === "index"}
                onChange={(next) => setWay(next ? "index" : "shelves")}
              />
            </span>
          </div>

          {notice && <p className="index-notice">{say(t, notice)}</p>}

          {way === "shelves" ? (
            <>
              {inHand.length > 0 && (
                <Hero
                  books={inHand}
                  at={heroAt}
                  onAt={setHeroAt}
                  covers={covers}
                  onOpen={open}
                />
              )}

              {/* Books still arriving keep a line above the shelves: they have
                * no cover to be set as one yet. */}
              {desk.pending.length > 0 && (
                <ol className="index-list index-arriving" aria-label={t("library.arriving")}>
                  {leaves.slice(0, desk.pending.length)}
                </ol>
              )}

              <Shelf
                title={t("library.shelf.readingNow")}
                books={readingNow}
                covers={covers}
                onOpen={open}
              />
              <Shelf
                title={t("library.shelf.recentlyAdded")}
                books={lately}
                covers={covers}
                onOpen={open}
              />
              <Shelf
                title={t("library.shelf.neverOpened")}
                books={unopened}
                covers={covers}
                onOpen={open}
              />

              {loaded && books.length === 0 && desk.pending.length === 0 && (
                <p className="index-empty">{t("library.empty")}</p>
              )}

              <section className="index-add">
                <h2 className="furniture">{t("library.addBook")}</h2>
                <Import desk={desk} />
              </section>
            </>
          ) : (
            <div className="leaves">
              <Import desk={desk} />

              {books.length > 1 && (
                <div className="index-tools">
                  <Search
                    ref={field}
                    className="index-filter"
                    aria-label={t("library.filter")}
                    placeholder={t("library.filter")}
                    clearLabel={t("ui.clear")}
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
                    label={t("library.order")}
                    showLabel
                    value={order}
                    options={ORDERS.map((value) => ({
                      value,
                      label: t(`library.order.${value}`),
                    }))}
                    onChange={setOrder}
                  />
                </div>
              )}

              {loaded && books.length === 0 && rows.length === 0 && (
                <p className="index-empty">{t("library.empty")}</p>
              )}

              {loaded && books.length > 0 && visible.length === 0 && (
                <p className="index-empty">
                  {t("library.noMatch", { query: words.quote(filter.trim()) })}
                </p>
              )}

              {/* Deliberately not a listbox: an option may not hold a control,
                * and every book here holds the way into its own studio. The
                * keyboard handler above owns the arrows and the row it is on
                * says so with `aria-current`. */}
              {rows.length > 0 && (
                <ol className="index-list" aria-label={t("library.list")}>
                  {leaves}
                </ol>
              )}

              {books.length > 0 && (
                <div className="index-foot">
                  {asking ? (
                    <>
                      <span className="index-question">
                        {question(words, chosenBooks.map((book) => book.title))}
                      </span>
                      <span className="index-actions">
                        <Button tone="secondary" onClick={removeChosen}>
                          {t("action.remove")}
                        </Button>
                        <Button tone="quiet" onClick={() => setAsking(false)}>
                          {t("action.keep")}
                        </Button>
                      </span>
                    </>
                  ) : chosen.length > 0 ? (
                    <>
                      <span className="furniture tnum">
                        {t("library.chosen", { count: chosen.length })}
                      </span>
                      <span className="index-actions">
                        <Button tone="secondary" onClick={() => setAsking(true)}>
                          {t("action.remove")}
                        </Button>
                        <Button tone="quiet" onClick={() => setChosen([])}>
                          {t("library.chooseNone")}
                        </Button>
                      </span>
                    </>
                  ) : (
                    <span className="index-hint">{t("library.hint")}</span>
                  )}
                </div>
              )}
            </div>
          )}
        </main>
      )}
    </div>
  );
}

/** One book's narration, or null both where the book has none and where the
 * engine would not say: the two read the same on the page. */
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

/** The marks in a book, reached from the rail rather than from the book. */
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
    <Quotations
      bookId={book.id}
      chapters={chapters}
      onOpen={onOpen}
      onClose={onClose}
      back="library"
    />
  );
}
