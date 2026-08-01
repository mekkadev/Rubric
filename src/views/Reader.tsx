/* The reading page.
 *
 * A single column of type between an inner and an outer margin, with a running
 * head above it and a folio below. The furniture withdraws while the reader is
 * reading and comes back when a hand moves. */

import { useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState } from "react";
import { useShell } from "../App";
import { api } from "../lib/ipc";
import { onJump } from "../lib/jump";
import { Folio } from "../components/Folio";
import { Marginalia, type Note } from "../components/Marginalia";
import { Paginator, type Layout, type MarkBox, type PaginatorHandle, type Selected } from "../components/Paginator";
import { RunningHead } from "../components/RunningHead";
import { useChapter } from "../hooks/useChapter";
import type { BookManifest } from "../types";
import "../styles/reader.css";

/** How long a still hand takes to be reading rather than looking. */
const DWELL = 2_000;
/** Progress goes to the engine no more often than this. */
const PROGRESS_INTERVAL = 2_000;
/** About two hundred words a minute, for the folio's estimate. */
const CHARS_PER_MINUTE = 1_000;
/** Trackpad travel that commits a turn. */
const SWIPE = 42;
/** A pause this long ends one two-finger gesture. */
const GESTURE_END = 140;
/** The outer margin must hold this many ems of its own type to be usable. */
const MARGIN_EMS = 13;

export function Reader({ bookId }: { bookId: string }) {
  const { go, settings } = useShell();
  const [manifest, setManifest] = useState<BookManifest | null>(null);
  const [chapter, setChapter] = useState(0);
  const [page, setPage] = useState(0);
  const [pages, setPages] = useState(1);
  const [anchor, setAnchor] = useState(0);
  const [length, setLength] = useState(0);
  const [boxes, setBoxes] = useState<MarkBox[]>([]);
  const [offer, setOffer] = useState<Selected | null>(null);
  const [reading, setReading] = useState(false);
  const [collapsed, setCollapsed] = useState(false);

  const rootRef = useRef<HTMLDivElement | null>(null);
  const marginRef = useRef<HTMLDivElement | null>(null);
  const pager = useRef<PaginatorHandle | null>(null);
  const pageRef = useRef(0);
  const pagesRef = useRef(1);
  const chapterRef = useRef(0);
  const chaptersRef = useRef(1);
  const anchorRef = useRef(0);
  const manifestRef = useRef<BookManifest | null>(null);
  const savedAt = useRef(0);

  const { html, marks, loading, failed, mark, annotate } = useChapter(bookId, chapter);

  useEffect(() => {
    let live = true;
    void api()
      .then((engine) => engine.openBook(bookId))
      .then((opened) => {
        if (!live) return;
        manifestRef.current = opened;
        chaptersRef.current = Math.max(1, opened.chapter_lengths.length);
        const at = opened.progress;
        chapterRef.current = at ? Math.min(at.chapter, chaptersRef.current - 1) : 0;
        anchorRef.current = at ? at.offset : 0;
        setChapter(chapterRef.current);
        setManifest(opened);
      })
      .catch(() => live && setManifest(null));
    return () => {
      live = false;
    };
  }, [bookId]);

  const goToPage = useCallback((target: number) => {
    pageRef.current = target;
    setPage(target);
  }, []);

  const stepChapter = useCallback((delta: number) => {
    const next = chapterRef.current + delta;
    if (next < 0 || next >= chaptersRef.current) return;
    // A backward step lands on the last page of what came before; the anchor is
    // clamped to the end of that chapter once it has been laid out.
    anchorRef.current = delta > 0 ? 0 : Number.MAX_SAFE_INTEGER;
    chapterRef.current = next;
    setChapter(next);
  }, []);

  const turn = useCallback(
    (delta: number) => {
      const next = pageRef.current + delta;
      if (next < 0) return stepChapter(-1);
      if (next >= pagesRef.current) return stepChapter(1);
      goToPage(next);
    },
    [goToPage, stepChapter],
  );

  // A jump from the palette or the quotations, arriving while this page is
  // already the one on screen. A different chapter lands through the same
  // anchor the chapter steps use; the same chapter is already measured, so it
  // moves at once.
  useEffect(
    () =>
      onJump((jump) => {
        if (jump.bookId !== bookId) return;
        const target = Math.max(0, Math.min(jump.chapter, chaptersRef.current - 1));
        anchorRef.current = jump.offset;
        if (target !== chapterRef.current) {
          chapterRef.current = target;
          setChapter(target);
          return;
        }
        const at = pager.current?.pageForOffset(jump.offset) ?? 0;
        goToPage(Math.max(0, Math.min(at, pagesRef.current - 1)));
      }),
    [bookId, goToPage],
  );

  const onLayout = useCallback(
    (layout: Layout) => {
      pagesRef.current = layout.pages;
      setPages(layout.pages);
      setLength(layout.length);
      setBoxes(layout.marks);
      const at = pager.current?.pageForOffset(anchorRef.current) ?? 0;
      goToPage(Math.max(0, Math.min(at, layout.pages - 1)));
    },
    [goToPage],
  );

  // The page the reader is on is remembered as the offset of its first
  // character, so a reflow can put them back on the same sentence.
  useLayoutEffect(() => {
    const handle = pager.current;
    // A chapter that has not arrived yet lays out empty; leaving the anchor
    // alone is what lets a backward chapter step land on the last page.
    if (!handle || handle.textLength() === 0) return;
    const at = handle.offsetForPage(page);
    anchorRef.current = at;
    setAnchor(at);
  }, [page, pages, html]);

  useEffect(() => {
    if (!manifest) return;
    const wait = Math.max(0, PROGRESS_INTERVAL - (Date.now() - savedAt.current));
    const timer = window.setTimeout(() => {
      savedAt.current = Date.now();
      saveProgress(manifestRef.current, chapterRef.current, anchorRef.current, pager.current);
    }, wait);
    return () => window.clearTimeout(timer);
  }, [anchor, chapter, manifest]);

  useEffect(() => {
    const onKey = (event: KeyboardEvent) => {
      if (isTyping(event.target)) return;
      switch (event.key) {
        case "ArrowRight":
        case "PageDown":
        case "j":
          turn(1);
          break;
        case "ArrowLeft":
        case "PageUp":
        case "k":
          turn(-1);
          break;
        case " ":
          turn(event.shiftKey ? -1 : 1);
          break;
        case "Home":
          goToPage(0);
          break;
        case "End":
          goToPage(Math.max(0, pagesRef.current - 1));
          break;
        case "Escape":
          go({ kind: "index" });
          break;
        default:
          return;
      }
      event.preventDefault();
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [turn, goToPage, go]);

  // Two fingers across the trackpad: one gesture, one turn.
  useEffect(() => {
    const root = rootRef.current;
    if (!root) return;
    let travel = 0;
    let armed = true;
    let idle = 0;
    const onWheel = (event: WheelEvent) => {
      if (Math.abs(event.deltaX) <= Math.abs(event.deltaY)) return;
      event.preventDefault();
      travel += event.deltaX;
      window.clearTimeout(idle);
      idle = window.setTimeout(() => {
        travel = 0;
        armed = true;
      }, GESTURE_END);
      if (!armed || Math.abs(travel) < SWIPE) return;
      armed = false;
      turn(travel > 0 ? 1 : -1);
    };
    root.addEventListener("wheel", onWheel, { passive: false });
    return () => {
      root.removeEventListener("wheel", onWheel);
      window.clearTimeout(idle);
    };
  }, [turn]);

  useEffect(() => {
    let timer = 0;
    const wake = () => {
      setReading(false);
      window.clearTimeout(timer);
      timer = window.setTimeout(() => setReading(true), DWELL);
    };
    wake();
    window.addEventListener("pointermove", wake);
    window.addEventListener("keydown", wake);
    return () => {
      window.clearTimeout(timer);
      window.removeEventListener("pointermove", wake);
      window.removeEventListener("keydown", wake);
    };
  }, []);

  useEffect(() => {
    const onPointerUp = (event: PointerEvent) => {
      const target = event.target;
      if (target instanceof Element && target.closest(".reader__offer")) return;
      const selected = pager.current?.readSelection() ?? null;
      if (!selected) {
        setOffer(null);
        return;
      }
      const box = rootRef.current?.getBoundingClientRect();
      setOffer({ ...selected, x: selected.x - (box?.left ?? 0), y: selected.y - (box?.top ?? 0) });
    };
    document.addEventListener("pointerup", onPointerUp);
    return () => document.removeEventListener("pointerup", onPointerUp);
  }, []);

  useEffect(() => {
    const margin = marginRef.current;
    if (!margin || typeof ResizeObserver === "undefined") return;
    const check = () => {
      const em = parseFloat(getComputedStyle(margin).fontSize) || 13;
      setCollapsed(margin.clientWidth < em * MARGIN_EMS);
    };
    const observer = new ResizeObserver(check);
    observer.observe(margin);
    check();
    return () => observer.disconnect();
  }, []);

  const notes = useMemo<Note[]>(() => {
    const numbers = new Map(marks.map((m, i) => [m.id, i + 1]));
    return boxes
      .filter((box) => box.page === page)
      .flatMap((box) => {
        const found = marks.find((m) => m.id === box.id);
        if (!found) return [];
        return [
          {
            id: found.id,
            index: numbers.get(found.id) ?? 0,
            top: box.top,
            text: found.text,
            note: found.note,
          },
        ];
      })
      .sort((a, b) => a.top - b.top);
  }, [boxes, marks, page]);

  const title = manifest?.meta.title ?? "";
  const chapterTitle = manifest?.chapter_titles[chapter] ?? null;
  const remaining = Math.max(0, length - anchor);

  return (
    <div className="reader" ref={rootRef} data-reading={reading ? "true" : "false"}>
      <RunningHead book={title} chapter={chapterTitle} />

      {failed ? (
        <p className="reader__notice">The chapter did not open.</p>
      ) : (
        <Paginator
          ref={pager}
          html={loading ? "" : html}
          lang={manifest?.meta.language ?? null}
          marks={marks}
          page={page}
          numbered={collapsed}
          revision={`${settings.face}:${settings.size}:${settings.measure}`}
          onLayout={onLayout}
        />
      )}

      <div className="reader__margin" ref={marginRef}>
        {!collapsed && <Marginalia notes={notes} collapsed={false} onNote={annotate} />}
      </div>

      {collapsed && marks.length > 0 && (
        <Marginalia notes={notes} collapsed onNote={annotate} />
      )}

      <Folio page={page + 1} minutes={Math.round(remaining / CHARS_PER_MINUTE)} />

      {offer && (
        <button
          className="reader__offer furniture"
          style={{ left: `${offer.x}px`, top: `${offer.y}px` }}
          onPointerDown={(event) => event.preventDefault()}
          onClick={() => {
            mark(offer.start, offer.end, offer.text);
            window.getSelection()?.removeAllRanges();
            setOffer(null);
          }}
        >
          Mark
        </button>
      )}
    </div>
  );
}

function isTyping(target: EventTarget | null): boolean {
  if (!(target instanceof HTMLElement)) return false;
  return target.isContentEditable || target.tagName === "TEXTAREA" || target.tagName === "INPUT";
}

function saveProgress(
  manifest: BookManifest | null,
  chapter: number,
  offset: number,
  pager: PaginatorHandle | null,
): void {
  if (!manifest) return;
  const lengths = manifest.chapter_lengths;
  const total = lengths.reduce((sum, n) => sum + n, 0) || 1;
  let before = 0;
  for (let i = 0; i < chapter && i < lengths.length; i++) before += lengths[i] ?? 0;
  const span = lengths[chapter] ?? 0;
  const measured = pager?.textLength() ?? 0;
  const within = measured > 0 ? span * Math.min(1, offset / measured) : 0;
  void api()
    .then((engine) =>
      engine.setProgress(manifest.id, {
        chapter,
        offset,
        percent: Math.max(0, Math.min(1, (before + within) / total)),
        updated_at: Math.round(Date.now() / 1000),
      }),
    )
    .catch(() => undefined);
}
