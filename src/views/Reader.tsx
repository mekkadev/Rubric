/* The reading page.
 *
 * A book open on a desk: its contents standing along the leading edge, and
 * beside them the page itself — one page, or above a threshold width the two
 * pages and the gutter of an open spread. The type sits between an inner and
 * an outer margin, with a running head above it and a folio below. The
 * furniture withdraws while the reader is reading and comes back when a hand
 * moves — unless they have asked for it to stay, which is what
 * settings.hideChrome says.
 *
 * Three surfaces can sit in the text area and the page does not care which:
 * the paginator and the scroller both reflow prose and answer the same handle,
 * and a fixed-layout book — a scanned PDF, a comic — is a stack of pictures of
 * paper that carries its own turning. The format in the manifest decides.
 *
 * Everything else on this page is apparatus: the ribbon at the head, the
 * marginalia and the author's footnotes in the outer margin, the line of
 * directions while a voice is reading aloud, and at the foot the strip of words
 * that leads out of the book. */

import { useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState } from "react";
import { onCommand, useShell } from "../App";
import { api } from "../lib/ipc";
import { onJump } from "../lib/jump";
import { Contents } from "../components/Contents";
import { Folio } from "../components/Folio";
import {
  Footnote,
  forgetNotes,
  noteCache,
  referenceAt,
  resolveNote,
  type ResolvedNote,
} from "../components/Footnote";
import { Furniture } from "../components/Furniture";
import { ImagePages } from "../components/ImagePages";
import { Marginalia, type Note } from "../components/Marginalia";
import {
  Paginator,
  readBaseline,
  type Layout,
  type MarkBox,
  type Selected,
  type SurfaceHandle,
} from "../components/Paginator";
import { PdfPages } from "../components/PdfPages";
import { Ribbon } from "../components/Ribbon";
import { RunningHead } from "../components/RunningHead";
import { Scroller } from "../components/Scroller";
import { Selection } from "../components/Selection";
import { Speech } from "../components/Speech";
import { useChapter } from "../hooks/useChapter";
import { markSpoken, useSpeech } from "../hooks/useSpeech";
import type { Bookmark, BookManifest, Format, Highlight, MarkerInk } from "../types";
import "../styles/reader.css";

/** How long a still hand takes to be reading rather than looking. */
const DWELL = 2_000;
/** Progress goes to the engine no more often than this. */
const PROGRESS_INTERVAL = 2_000;
/** Reading time is banked this often, and only what was spent with the window
 * in front. A shorter beat writes to the library file for no more accuracy. */
const LOG_INTERVAL = 60_000;
/** About two hundred words a minute, for the folio's estimate. */
const CHARS_PER_MINUTE = 1_000;
/** Trackpad travel that commits a turn. */
const SWIPE = 42;
/** A pause this long ends one two-finger gesture. */
const GESTURE_END = 140;
/** A vertical delta at least this large is a mouse wheel, not a trackpad. */
const NOTCH = 40;
/** One notch, one page: a wheel cannot turn again until this has passed. */
const NOTCH_REST = 90;
/** Pointer travel beyond this was a drag across text, not a click. */
const DRAG_SLOP = 6;
/** The share of the page width on each side that turns when clicked. */
const TURN_ZONE = 0.28;
/** The outer margin must hold this many ems of its own type to be usable. */
const MARGIN_EMS = 13;
/** Characters of the page taken as its name when a place is kept there. */
const LABEL = 60;

/** Formats with no prose to reflow: they are shown, not set. */
const FIXED: readonly Format[] = ["pdf", "cbz"];

/* The book on the desk: the contents along the leading edge, the page beside
 * them. It is a bare line of layout and it draws nothing — no ground, no rule,
 * no padding of its own — so the page keeps its own canon and, just as
 * important, `.reader` still measures exactly the paper the page has. The
 * paginator reads the room for a second column off that element; a contents
 * column standing inside it would have it setting a spread on paper it does
 * not have.
 *
 * A sheet laid on the page — the settings, a translation — takes its width off
 * the trailing edge of `.reading`, so the book re-sets itself into the paper
 * that is still showing rather than being cut down the middle of the recto. The
 * rule that does it is in base.css, with the other pages that answer a sheet the
 * same way; the surfaces below need no part in it, because a narrower `.reader`
 * is a resize and they already answer resizes.
 *
 * These rules are here rather than in src/styles because this file is the only
 * thing that sets a book out this way. Every value is a token. */
const PAGE = `
.reading {
  display: flex;
  align-items: stretch;
  height: 100%;
  min-height: 0;
}

.reading > .reader {
  flex: 1 1 auto;
  min-width: 0;
}
`;

interface OpenNote {
  /** Distance from the top of the text area, snapped to the baseline. */
  top: number;
  note: ResolvedNote;
}

export function Reader({ bookId }: { bookId: string }) {
  const { go, settings, update } = useShell();
  const [manifest, setManifest] = useState<BookManifest | null>(null);
  const [chapter, setChapter] = useState(0);
  const [page, setPage] = useState(0);
  const [pages, setPages] = useState(1);
  const [anchor, setAnchor] = useState(0);
  const [extent, setExtent] = useState(1);
  const [length, setLength] = useState(0);
  const [boxes, setBoxes] = useState<MarkBox[]>([]);
  const [offer, setOffer] = useState<Selected | null>(null);
  const [reading, setReading] = useState(false);
  const [collapsed, setCollapsed] = useState(false);
  const [footnote, setFootnote] = useState<OpenNote | null>(null);
  /* The places kept in this book, held here because two things show them: the
   * ribbon at the head of the page, which is where one is laid, and the
   * contents, which lists them under the chapters. One fetch, one truth. */
  const [kept, setKept] = useState<Bookmark[]>([]);
  const [cover, setCover] = useState<string | null>(null);
  /** A mark just made in order to be written against: its note opens itself. */
  const [opened, setOpened] = useState<string | null>(null);

  const rootRef = useRef<HTMLDivElement | null>(null);
  const marginRef = useRef<HTMLDivElement | null>(null);
  const pager = useRef<SurfaceHandle | null>(null);
  const pageRef = useRef(0);
  const pagesRef = useRef(1);
  const chapterRef = useRef(0);
  const chaptersRef = useRef(1);
  const anchorRef = useRef(0);
  const manifestRef = useRef<BookManifest | null>(null);
  const savedAt = useRef(0);

  const format = manifest?.format ?? null;
  const fixed = format !== null && FIXED.includes(format);
  /* A comic's chapters are its pages and each one is a whole image; asking the
   * engine for one before the format is known would fetch a megabyte of
   * artwork to throw away. Prose waits for the manifest too — it needs the
   * remembered place from it in any case. */
  const { html, marks, loading, failed, mark, annotate } = useChapter(
    manifest && !fixed ? bookId : null,
    chapter,
  );

  /* The board, fetched once by the page and handed to the contents. It is the
   * first thing on a contents page as it is the first thing on a book. */
  useEffect(() => {
    let live = true;
    setCover(null);
    void api()
      .then((engine) => engine.coverUrl(bookId))
      .then((url) => live && setCover(url))
      .catch(() => undefined);
    return () => {
      live = false;
    };
  }, [bookId]);

  const htmlRef = useRef("");
  htmlRef.current = html;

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
  // character, so a reflow can put them back on the same sentence. The span it
  // covers is remembered with it: a place kept on this page must still read as
  // this page after the type has been re-set.
  useLayoutEffect(() => {
    const handle = pager.current;
    // A chapter that has not arrived yet lays out empty; leaving the anchor
    // alone is what lets a backward chapter step land on the last page.
    if (!handle || handle.textLength() === 0) return;
    const at = handle.offsetForPage(page);
    const next =
      page + 1 < pagesRef.current ? handle.offsetForPage(page + 1) : handle.textLength();
    anchorRef.current = at;
    setAnchor(at);
    setExtent(Math.max(1, next - at));
  }, [page, pages, html]);

  useEffect(() => {
    if (!manifest || fixed) return;
    const wait = Math.max(0, PROGRESS_INTERVAL - (Date.now() - savedAt.current));
    const timer = window.setTimeout(() => {
      savedAt.current = Date.now();
      const measured = pager.current?.textLength() ?? 0;
      const at = manifestRef.current;
      if (!at) return;
      write(at.id, chapterRef.current, anchorRef.current, {
        percent: share(at, chapterRef.current, anchorRef.current, measured),
      });
    }, wait);
    return () => window.clearTimeout(timer);
  }, [anchor, chapter, manifest, fixed]);

  /* A PDF counts pages, not characters: the page is the whole position. A
   * comic saves its own — the engine models each of its images as a chapter,
   * and two writers would fight over the same row. */
  const onSheet = useCallback((at: number, count: number) => {
    const id = manifestRef.current?.id;
    if (!id || count <= 0) return;
    const now = Date.now();
    if (now - savedAt.current < PROGRESS_INTERVAL) return;
    savedAt.current = now;
    write(id, 0, at, { percent: (at + 1) / count });
  }, []);

  /* Time spent reading, banked a minute at a time and only while the window is
   * in front. A reader who left the book open and went to lunch did not read
   * for an hour. */
  useEffect(() => {
    if (!manifest) return;
    let owed = 0;
    let since = present() ? Date.now() : 0;
    const gather = () => {
      if (since === 0) return;
      owed += Date.now() - since;
      since = 0;
    };
    const resume = () => {
      if (since === 0 && present()) since = Date.now();
    };
    const bank = () => {
      gather();
      const seconds = Math.floor(owed / 1000);
      if (seconds > 0) {
        owed -= seconds * 1000;
        void api()
          .then((engine) => engine.logReading(bookId, seconds))
          .catch(() => undefined);
      }
      resume();
    };
    const onVisibility = () => (document.hidden ? gather() : resume());
    const timer = window.setInterval(bank, LOG_INTERVAL);
    window.addEventListener("blur", gather);
    window.addEventListener("focus", resume);
    document.addEventListener("visibilitychange", onVisibility);
    return () => {
      window.clearInterval(timer);
      window.removeEventListener("blur", gather);
      window.removeEventListener("focus", resume);
      document.removeEventListener("visibilitychange", onVisibility);
      bank();
    };
  }, [bookId, manifest]);

  const speech = useSpeech({
    html: loading ? "" : html,
    chapter,
    chapters: chaptersRef.current,
    language: manifest?.meta.language ?? null,
    settings,
    onChapter: (next) => {
      anchorRef.current = 0;
      chapterRef.current = next;
      setChapter(next);
    },
    onOffset: (offset) => {
      const at = pager.current?.pageForOffset(offset) ?? 0;
      goToPage(Math.max(0, Math.min(at, pagesRef.current - 1)));
    },
    onRate: (speechRate) => update({ speechRate }),
  });

  const speechRef = useRef(speech);
  speechRef.current = speech;

  /** Take the offer: the passage becomes one of the reader's marks, in the ink
   * the offer was pressed in. A mark replaces the selection it was made from,
   * so the selection goes with it. */
  const keep = useCallback(
    (taken: Selected, ink: MarkerInk) => {
      void mark(taken.start, taken.end, taken.text, ink);
      window.getSelection()?.removeAllRanges();
    },
    [mark],
  );

  /** The same, and then the note beside it opens for writing. The mark has to
   * exist before it can be written against, so the field is asked for by the
   * name the engine gives it back. */
  const keepAndWrite = useCallback(
    (taken: Selected, ink: MarkerInk) => {
      void mark(taken.start, taken.end, taken.text, ink).then(
        (made: Highlight | null) => made && setOpened(made.id),
      );
      window.getSelection()?.removeAllRanges();
    },
    [mark],
  );

  const dismiss = useCallback(() => setOffer(null), []);

  const aloud = useCallback(() => {
    const voice = speechRef.current;
    if (voice.speaking) voice.stop();
    else voice.start(anchorRef.current);
  }, []);

  /** Read aloud from the passage in hand rather than from the top of the page:
   * the reader pointed at where they wanted the voice to begin. */
  const speakFrom = useCallback((taken: Selected) => {
    speechRef.current.start(taken.start);
  }, []);

  // What the menu bar asks for that only this page can do.
  useEffect(() => onCommand((command) => command === "speech" && aloud()), [aloud]);

  // The sentence being spoken is washed in the text itself, through the custom
  // highlight registry — no node is touched, so the offsets everything on this
  // page is measured in cannot move under it.
  useEffect(() => {
    const flow = rootRef.current?.querySelector<HTMLElement>(".reader__flow") ?? null;
    markSpoken(flow, speech.sentence);
  }, [speech.sentence]);

  useEffect(() => () => markSpoken(null, null), []);

  useEffect(() => {
    const onKey = (event: KeyboardEvent) => {
      if (isTyping(event.target)) return;
      if (event.key === "Escape") {
        event.preventDefault();
        go({ kind: "index" });
        return;
      }
      // A fixed-layout surface binds its own keys, to its own root, and answers
      // every one of these itself. Two handlers would turn two pages.
      if (fixed) return;
      switch (event.key) {
        case "ArrowRight":
        case "PageDown":
        case "j":
        case "l":
          turn(1);
          break;
        case "ArrowLeft":
        case "PageUp":
        case "k":
        case "h":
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
        default:
          return;
      }
      event.preventDefault();
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [turn, goToPage, go, fixed]);

  // Everything that is not the keyboard: two fingers across the trackpad, a
  // mouse wheel, and the back and forward buttons on the side of a mouse.
  //
  // The trackpad and the wheel are the same event with different shapes. A
  // trackpad sends a long stream of small deltas, mostly horizontal, and needs
  // a distance threshold and a rest before it will turn again — otherwise one
  // flick pages through half a chapter. A wheel sends a few large deltas,
  // vertical, and a reader expects each notch to be a page.
  useEffect(() => {
    const root = rootRef.current;
    if (!root || fixed) return;
    let travel = 0;
    let armed = true;
    let idle = 0;
    const onWheel = (event: WheelEvent) => {
      const horizontal = Math.abs(event.deltaX) > Math.abs(event.deltaY);
      const delta = horizontal ? event.deltaX : event.deltaY;
      if (delta === 0) return;
      event.preventDefault();

      // A wheel notch is a page. `deltaMode` of 0 with a large jump is a real
      // wheel; a trackpad's pixel deltas arrive small and continuous.
      if (!horizontal && (event.deltaMode !== 0 || Math.abs(delta) >= NOTCH)) {
        if (!armed) return;
        armed = false;
        window.clearTimeout(idle);
        idle = window.setTimeout(() => {
          armed = true;
        }, NOTCH_REST);
        turn(delta > 0 ? 1 : -1);
        return;
      }

      travel += delta;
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
  }, [turn, fixed]);

  // The side buttons of a mouse. Browsers number them 3 and 4 and call them
  // back and forward; in a book they are the same thing as the arrow keys.
  useEffect(() => {
    if (fixed) return;
    const stop = (event: MouseEvent) => {
      if (event.button !== 3 && event.button !== 4) return;
      event.preventDefault();
      if (event.type === "auxclick") turn(event.button === 3 ? -1 : 1);
    };
    window.addEventListener("auxclick", stop);
    window.addEventListener("mousedown", stop);
    return () => {
      window.removeEventListener("auxclick", stop);
      window.removeEventListener("mousedown", stop);
    };
  }, [turn, fixed]);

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

  /* A note is the author's, and a click on its call must not navigate: the
   * target's text is fetched and set in the outer margin beside the line that
   * called it, which is where a printed book has always put it.
   *
   * Only a reference inside this chapter can be resolved: `res:` names a
   * chapter by an id the manifest does not carry, so a reference into another
   * chapter has nothing to load and simply does nothing. */
  const notes = useMemo(() => noteCache(), []);

  useEffect(() => {
    forgetNotes(notes, null);
    setFootnote(null);
    setOpened(null);
  }, [chapter, notes]);

  useEffect(() => {
    setFootnote(null);
    setOpened(null);
  }, [page]);

  useEffect(() => {
    const root = rootRef.current;
    if (!root || fixed) return;
    const onClick = (event: MouseEvent) => {
      const reference = referenceAt(event.target);
      if (!reference) return;
      // `res:` is not an address a webview can follow in any case.
      event.preventDefault();
      const call = event.target instanceof Element ? event.target.closest("a[href]") : null;
      const area = root.querySelector(".reader__frame") ?? root.querySelector(".reader__scroll");
      const baseline = readBaseline(root);
      const top =
        call && area
          ? Math.max(
              0,
              Math.round(
                (call.getBoundingClientRect().top - area.getBoundingClientRect().top) / baseline,
              ) * baseline,
            )
          : 0;
      const sign = call?.textContent?.trim().slice(0, 4) || "*";
      void resolveNote(reference, async (id) => (id === null ? htmlRef.current : null), notes)
        .then((text) => text && setFootnote({ top, note: { reference, mark: sign, text } }))
        .catch(() => undefined);
    };
    root.addEventListener("click", onClick, { capture: true });
    return () => root.removeEventListener("click", onClick, { capture: true });
  }, [fixed, notes]);

  // One handler for the two things a click on the page can mean: the end of a
  // selection, or a turn.
  //
  // Clicking the outer thirds of the page turns it, which is the first thing
  // anyone tries. It must not fire when the click was really a drag across
  // text, when something was selected, or when the click landed on a control.
  useEffect(() => {
    if (fixed) return;
    let from: { x: number; y: number } | null = null;

    const onPointerDown = (event: PointerEvent) => {
      from = event.button === 0 ? { x: event.clientX, y: event.clientY } : null;
    };

    const onPointerUp = (event: PointerEvent) => {
      const target = event.target;
      // The line of words the passage offers, and the sheet TRANSLATE opens.
      // A press inside either is about the passage, never about the page.
      if (target instanceof Element && target.closest(".selection, .translation")) return;

      const selected = pager.current?.readSelection() ?? null;
      if (selected) {
        const box = rootRef.current?.getBoundingClientRect();
        setOffer({
          ...selected,
          x: selected.x - (box?.left ?? 0),
          y: selected.y - (box?.top ?? 0),
        });
        from = null;
        return;
      }
      setOffer(null);

      const start = from;
      from = null;
      if (!settings.clickToTurn) return;
      /* Only the page turns. The contents stand beside it and are not part of
       * it: a press on their paper is a press on the contents, and the outer
       * thirds that turn a page are the outer thirds of the page itself. */
      const region = rootRef.current;
      if (!region || !(target instanceof Node) || !region.contains(target)) return;
      if (!start || event.button !== 0) return;
      if (Math.hypot(event.clientX - start.x, event.clientY - start.y) > DRAG_SLOP) return;
      if (
        target instanceof Element &&
        target.closest("a, button, input, textarea, .reader__foot, .ribbon")
      ) {
        return;
      }
      const box = rootRef.current?.getBoundingClientRect();
      if (!box) return;
      const across = (event.clientX - box.left) / box.width;
      if (across > 1 - TURN_ZONE) turn(1);
      else if (across < TURN_ZONE) turn(-1);
    };

    document.addEventListener("pointerdown", onPointerDown);
    document.addEventListener("pointerup", onPointerUp);
    return () => {
      document.removeEventListener("pointerdown", onPointerDown);
      document.removeEventListener("pointerup", onPointerUp);
    };
  }, [turn, fixed, settings.clickToTurn]);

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

  /** The reader asked for their notes in the text, or the window has no outer
   * margin left to set them in. Either way the margin is not used. */
  const inMargin = settings.notes === "margin" && !collapsed;

  const marginalia = useMemo<Note[]>(() => {
    const numbers = new Map(marks.map((m, i) => [m.id, i + 1]));
    const list: Note[] = boxes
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
            ink: found.ink,
          },
        ];
      });
    // With no margin left the note is set at the foot of the page instead, by
    // the Footnote component; it must not also appear in the apparatus.
    if (footnote && inMargin) {
      list.push({
        id: footnote.note.reference,
        index: 0,
        top: footnote.top,
        text: footnote.note.text,
        note: null,
        kind: "footnote",
        mark: footnote.note.mark,
      });
    }
    return list.sort((a, b) => a.top - b.top);
  }, [boxes, marks, page, footnote, inMargin]);

  /** The chapter's visible text, in the same coordinate the surfaces and the
   * marks use, so a kept place can be named by the words it starts with. */
  const plain = useMemo(() => textOf(loading ? "" : html), [html, loading]);

  /** One rule for every mark not made in the vermilion; see `washes`. */
  const inks = useMemo(() => washes(marks), [marks]);

  const title = manifest?.meta.title ?? "";
  const chapterTitle = manifest?.chapter_titles[chapter] ?? null;
  const remaining = Math.max(0, length - anchor);
  const withdrawn = reading && settings.hideChrome;
  const percent = manifest ? share(manifest, chapter, anchor, length) : 0;

  if (fixed) {
    const at = manifest?.progress?.offset ?? 0;
    return (
      <div
        className="reader reader--fixed"
        ref={rootRef}
        data-reading={withdrawn ? "true" : "false"}
      >
        {format === "cbz" ? (
          <ImagePages
            bookId={bookId}
            title={title}
            initialPage={manifest?.progress?.chapter ?? 0}
          />
        ) : (
          <PdfPages bookId={bookId} initialPage={at} onPage={onSheet} />
        )}
        <Furniture bookId={bookId} reflowed={false} />
      </div>
    );
  }

  const Surface = settings.flow === "scroll" ? Scroller : Paginator;

  return (
    <div className="reading">
      <style>{PAGE}</style>
      <style>{inks}</style>

      {/* The contents page, standing along the leading edge as a book's does.
        * It is drawn or put away by settings.contents, which is what the word
        * at the foot of the page and the row in the settings both write.
        * DESIGN §5b. */}
      <Contents
        bookId={bookId}
        manifest={manifest}
        chapter={chapter}
        bookmarks={kept}
        cover={cover}
      />

      <div className="reader" ref={rootRef} data-reading={withdrawn ? "true" : "false"}>
        <RunningHead book={title} chapter={chapterTitle} />

        <Ribbon
          bookId={bookId}
          chapter={chapter}
          offset={anchor}
          extent={extent}
          label={nameOf(plain, anchor)}
          onChange={setKept}
        />

        {failed ? (
          <p className="reader__notice">The chapter did not open.</p>
        ) : (
          <Surface
            ref={pager}
            html={loading ? "" : html}
            lang={manifest?.meta.language ?? null}
            marks={marks}
            page={page}
            numbered={!inMargin}
            revision={revisionOf(settings)}
            spread={settings.spread}
            onLayout={onLayout}
            onPage={goToPage}
          />
        )}

        <div className="reader__margin" ref={marginRef}>
          {inMargin && (
            <Marginalia
              notes={marginalia}
              collapsed={false}
              onNote={annotate}
              opened={opened}
            />
          )}
        </div>

        {/* The notes row holds one thing at a time: the voice's line while it
          * is reading, otherwise the apparatus for a page with no margin to
          * set it in. */}
        {speech.speaking ? (
          <Speech speech={speech} lang={manifest?.meta.language ?? null} />
        ) : (
          !inMargin &&
          marginalia.length > 0 && <Marginalia notes={marginalia} collapsed onNote={annotate} />
        )}

        {!inMargin && footnote && (
          <Footnote note={footnote.note} onDismiss={() => setFootnote(null)} />
        )}

        <Furniture
          bookId={bookId}
          aloud={speech.available ? speech.speaking : undefined}
          onAloud={speech.available ? aloud : undefined}
        >
          <Folio
            page={page + 1}
            pages={pages}
            percent={percent}
            minutes={Math.round(remaining / CHARS_PER_MINUTE)}
          />
        </Furniture>

        {/* What the passage in hand offers: the four inks and the words. It is
          * placed in the page's own coordinates, which is why it is set here
          * inside `.reader` and not beside it. */}
        {offer && (
          <Selection
            selected={offer}
            onMark={keep}
            onNote={inMargin ? keepAndWrite : undefined}
            onSpeak={speech.available ? speakFrom : undefined}
            onDismiss={dismiss}
          />
        )}
      </div>
    </div>
  );
}

/** The ink of each ink. DESIGN §3 carries their values and base.css names
 * them, beside the paper stocks whose vermilion the first of them follows. */
const MARKER: Readonly<Record<MarkerInk, string>> = {
  rubric: "var(--ink-rubric)",
  ochre: "var(--ink-ochre)",
  verdigris: "var(--ink-verdigris)",
  azure: "var(--ink-azure)",
};

/* Each mark in its own wash.
 *
 * The surface wraps a mark in `<mark class="mark" data-mark="…">` and knows
 * nothing about inks, so the ink is put on the page here, as one rule per mark
 * that is not in the vermilion — the vermilion is what the stylesheet already
 * washes them all in. Writing it as CSS rather than reaching into the wrapped
 * text means the wash survives every re-setting of the type: the surface
 * rebuilds those elements whenever the measure, the face or the window
 * changes, and a rule does not have to be put back afterwards.
 *
 * The strength is the same 14% every wash in the product is mixed at, so no
 * ink shouts louder than another — which is the whole point of having four.
 * An id that is not a plain name is left alone rather than written into a
 * selector. */
function washes(marks: readonly Highlight[]): string {
  const rules: string[] = [];
  for (const mark of marks) {
    if (mark.ink === undefined || mark.ink === "rubric") continue;
    if (!/^[A-Za-z0-9_-]+$/.test(mark.id)) continue;
    rules.push(
      `.reader__flow .mark[data-mark="${mark.id}"] {` +
        ` --marker: ${MARKER[mark.ink]};` +
        ` background: color-mix(in oklab, var(--marker) 14%, transparent);` +
        ` }`,
    );
  }
  return rules.join("\n");
}

function isTyping(target: EventTarget | null): boolean {
  if (!(target instanceof HTMLElement)) return false;
  return target.isContentEditable || target.tagName === "TEXTAREA" || target.tagName === "INPUT";
}

/** Whether the reader is in front of the window at all. */
function present(): boolean {
  return document.hasFocus() && !document.hidden;
}

/** Everything that changes where a line breaks. A surface re-measures when
 * this changes, and the reader keeps their place because the anchor is a
 * character offset and not a page. */
function revisionOf(settings: {
  face: string;
  size: number;
  measure: number;
  leading: number;
  paragraphSpace: number;
  justified: boolean;
  hyphenate: boolean;
}): string {
  return [
    settings.face,
    settings.size,
    settings.measure,
    settings.leading,
    settings.paragraphSpace,
    settings.justified,
    settings.hyphenate,
  ].join(":");
}

/** How far through the whole book a position is, 0–1. */
function share(
  manifest: BookManifest,
  chapter: number,
  offset: number,
  measured: number,
): number {
  const lengths = manifest.chapter_lengths;
  const total = lengths.reduce((sum, n) => sum + n, 0) || 1;
  let before = 0;
  for (let i = 0; i < chapter && i < lengths.length; i++) before += lengths[i] ?? 0;
  const span = lengths[chapter] ?? 0;
  const within = measured > 0 ? span * Math.min(1, offset / measured) : 0;
  return Math.max(0, Math.min(1, (before + within) / total));
}

function write(
  id: string,
  chapter: number,
  offset: number,
  at: { percent: number },
): void {
  void api()
    .then((engine) =>
      engine.setProgress(id, {
        chapter,
        offset,
        percent: Math.max(0, Math.min(1, at.percent)),
        updated_at: Math.round(Date.now() / 1000),
      }),
    )
    .catch(() => undefined);
}

/** The chapter's visible text: its text nodes joined in document order, which
 * is the same string the surfaces build their offsets against. Parsed into an
 * inert document, so nothing in it loads or runs. */
function textOf(html: string): string {
  if (!html) return "";
  try {
    const doc = document.implementation.createHTMLDocument("");
    doc.body.innerHTML = html;
    return doc.body.textContent ?? "";
  } catch {
    return "";
  }
}

/** The first words of a page, which is what a place kept there is called. */
function nameOf(text: string, offset: number): string {
  const words = text.slice(offset, offset + LABEL * 2).replace(/\s+/g, " ").trim();
  if (words.length <= LABEL) return words;
  const cut = words.lastIndexOf(" ", LABEL);
  return `${words.slice(0, cut > 0 ? cut : LABEL).trimEnd()}…`;
}
