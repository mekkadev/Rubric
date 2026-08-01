/* The library: a typeset index, one line of type per book.
 *
 * The list never moves. A cover is revealed in the outer margin, a book still
 * arriving holds its own line in muted ink, and the order is chosen from a line
 * of words rather than a control. */

import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { useShell } from "../App";
import { api } from "../lib/ipc";
import type { BookSummary } from "../types";
import { Entry } from "../components/Entry";
import { Import, messageFrom, useImport, type PendingImport } from "../components/Import";
import "../styles/index.css";

type Order = "added" | "read" | "author" | "title";

const ORDERS: readonly { key: Order; words: string }[] = [
  { key: "added", words: "recently added" },
  { key: "read", words: "recently read" },
  { key: "author", words: "author" },
  { key: "title", words: "title" },
];

const collator = new Intl.Collator(undefined, { sensitivity: "base", numeric: true });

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

type Row =
  | { key: string; kind: "pending"; pending: PendingImport }
  | { key: string; kind: "book"; book: BookSummary };

const domId = (key: string) => `entry-${key}`;

export function Index() {
  const { go } = useShell();
  const [books, setBooks] = useState<BookSummary[]>([]);
  const [loaded, setLoaded] = useState(false);
  const [order, setOrder] = useState<Order>("added");
  const [selected, setSelected] = useState<string | null>(null);
  const [hovered, setHovered] = useState<string | null>(null);
  const [confirming, setConfirming] = useState<string | null>(null);
  const [covers, setCovers] = useState<Record<string, string>>({});
  const [notice, setNotice] = useState("");
  const asked = useRef<Set<string>>(new Set());

  // The engine returns the existing entry when a book is imported twice, so an
  // arrival replaces rather than duplicates.
  const keep = useCallback((book: BookSummary) => {
    setBooks((list) => [book, ...list.filter((held) => held.id !== book.id)]);
  }, []);

  const desk = useImport(keep);

  useEffect(() => {
    let live = true;
    api()
      .then((engine) => engine.libraryList())
      .then((list) => {
        if (!live) return;
        setBooks(list);
        setLoaded(true);
      })
      .catch((reason: unknown) => {
        if (!live) return;
        setNotice(messageFrom(reason));
        setLoaded(true);
      });
    return () => {
      live = false;
    };
  }, []);

  const rows = useMemo<Row[]>(
    () => [
      ...desk.pending.map((pending) => ({ key: pending.key, kind: "pending" as const, pending })),
      ...inOrder(books, order).map((book) => ({ key: book.id, kind: "book" as const, book })),
    ],
    [desk.pending, books, order],
  );

  const revealed = hovered ?? selected;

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
    if (!selected) return;
    document.getElementById(domId(selected))?.scrollIntoView({ block: "nearest" });
  }, [selected]);

  const open = useCallback((id: string) => go({ kind: "reader", bookId: id }), [go]);

  const remove = useCallback((id: string) => {
    setConfirming(null);
    api()
      .then((engine) => engine.removeBook(id))
      .then(() => setBooks((list) => list.filter((book) => book.id !== id)))
      .catch((reason: unknown) => setNotice(messageFrom(reason)));
  }, []);

  useEffect(() => {
    const onKey = (event: KeyboardEvent) => {
      const target = event.target;
      if (target instanceof HTMLInputElement || target instanceof HTMLTextAreaElement) return;
      if (event.metaKey || event.ctrlKey || event.altKey || rows.length === 0) return;

      const at = rows.findIndex((row) => row.key === selected);

      if (event.key === "ArrowDown" || event.key === "ArrowUp") {
        event.preventDefault();
        const step = event.key === "ArrowDown" ? 1 : -1;
        const next =
          at < 0
            ? step > 0
              ? 0
              : rows.length - 1
            : Math.min(rows.length - 1, Math.max(0, at + step));
        const row = rows[next];
        if (!row) return;
        setSelected(row.key);
        setConfirming(null);
        return;
      }

      const current = at < 0 ? undefined : rows[at];
      if (!current) return;

      if (event.key === "Enter") {
        event.preventDefault();
        if (current.kind === "book") {
          if (confirming === current.key) remove(current.book.id);
          else open(current.book.id);
        } else if (current.pending.failed) {
          desk.dismiss(current.key);
        }
        return;
      }

      if (event.key === "Backspace" || event.key === "Delete") {
        event.preventDefault();
        if (current.kind === "book") setConfirming(current.key);
        else if (current.pending.failed) desk.dismiss(current.key);
        return;
      }

      if (event.key === "Escape") {
        if (confirming) setConfirming(null);
        else setSelected(null);
      }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [rows, selected, confirming, open, remove, desk]);

  return (
    <main className="index">
      <div className="index-head">
        <span className="furniture">the library</span>
        {books.length > 0 && (
          <span className="furniture tnum">
            {books.length === 1 ? "1 book" : `${books.length} books`}
          </span>
        )}
      </div>

      <Import desk={desk} />

      {notice && <p className="index-notice">{notice}</p>}

      {books.length > 1 && (
        <div className="index-sort">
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

      {loaded && rows.length === 0 && (
        <p className="index-empty">Nothing here yet. Drop an EPUB anywhere on this page.</p>
      )}

      {rows.length > 0 && (
        <ol
          className="index-list"
          role="listbox"
          aria-label="The library"
          tabIndex={0}
          aria-activedescendant={selected ? domId(selected) : undefined}
        >
          {rows.map((row) =>
            row.kind === "book" ? (
              <Entry
                key={row.key}
                domId={domId(row.key)}
                title={row.book.title}
                authors={row.book.authors}
                percent={row.book.progress?.percent ?? null}
                state={confirming === row.key ? { kind: "confirming" } : { kind: "ready" }}
                selected={selected === row.key}
                cover={revealed === row.key ? covers[row.book.id] ?? null : null}
                onOpen={() => {
                  setSelected(row.key);
                  if (confirming === row.key) remove(row.book.id);
                  else open(row.book.id);
                }}
                onHover={(over) => setHovered(over ? row.key : null)}
              />
            ) : (
              <Entry
                key={row.key}
                domId={domId(row.key)}
                title={row.pending.title}
                authors={[]}
                percent={null}
                state={{
                  kind: row.pending.failed ? "failed" : "working",
                  words: row.pending.words,
                }}
                selected={selected === row.key}
                cover={null}
                onOpen={() => {
                  setSelected(row.key);
                  if (row.pending.failed) desk.dismiss(row.key);
                }}
                onHover={(over) => setHovered(over ? row.key : null)}
              />
            ),
          )}
        </ol>
      )}
    </main>
  );
}
