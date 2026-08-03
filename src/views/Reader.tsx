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
 * that leads out of the book.
 *
 * There are two voices, and the page treats them as one thing. A book the
 * studio has already rendered is listened to: whole chapters of audio with a
 * table of timings, which is why it can be stepped by sentences, slept to and
 * followed exactly. A book that has not been rendered — or a chapter of it that
 * has not — is read by the system synthesiser as it goes. READ ALOUD starts
 * whichever of the two this chapter has, and the sentence being spoken is
 * washed in the text either way.
 *
 * The two voices count characters differently, and the page is where that is
 * settled. Every offset on this page — the anchor, a selection, a mark — is an
 * offset into the chapter's text nodes as the reading surfaces concatenate
 * them. The engine's timings are offsets into the same chapter by
 * core/src/sanitize.rs::text_of, which collapses runs of whitespace, so the two
 * drift apart by the number of collapsed characters before a position. The
 * table that translates between them is built with the rest of the chapter, in
 * hooks/useAhead.ts, and read here through `toSpoken` and `toPage`; nothing
 * hands a position from one voice to the other without going through it.
 *
 * The chapter itself arrives the same way. hooks/useAhead.ts keeps the chapter
 * in hand and its two neighbours fetched, parsed and — for the one the reader
 * is walking towards — already set offscreen, on idle and never under a hand,
 * so that a chapter boundary is a lookup and not a wait. Every gesture on this
 * page tells it so, which is what the `hold()` calls below are. */

import { useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState } from "react";
import { onCommand, useShell } from "../App";
import { api } from "../lib/ipc";
import { onJump } from "../lib/jump";
import { Contents } from "../components/Contents";
import { Folio } from "../components/Folio";
import { Listening } from "../components/Listening";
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
import { useAhead, type Offsets } from "../hooks/useAhead";
import { useChapter } from "../hooks/useChapter";
import { useLang, useLangSetting } from "../hooks/useLang";
import {
  markNarrated,
  useNarration,
  type NarrationState,
} from "../hooks/useNarration";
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
  /* The interface's language, settled by the page in front. See Index.tsx. */
  useLangSetting(settings.lang);
  const { t } = useLang();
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
  /* The rendered voice, held so that the turning, the foot strip and the
   * selection line can all reach the current one without being rebuilt every
   * time it reports a new position — which, while a book is being listened to,
   * is four times a second. */
  const narrationRef = useRef<NarrationState | null>(null);

  const format = manifest?.format ?? null;
  const fixed = format !== null && FIXED.includes(format);
  const chapters = manifest ? Math.max(1, manifest.chapter_lengths.length) : 1;
  /** Everything that changes where a line breaks, and so what the cache of
   * prepared chapters is keyed by. */
  const revision = revisionOf(settings);
  /** The reader asked for their notes in the text, or the window has no outer
   * margin left to set them in. Either way the margin is not used. */
  const inMargin = settings.notes === "margin" && !collapsed;

  /* The chapter in hand, the one after it and the one before it: fetched,
   * parsed and — for the one the reader is walking towards — set offscreen,
   * on idle and never during a gesture. The book's id goes in here from the
   * moment the book is chosen rather than from the manifest, because the
   * chapter it opens at is the one chapter nothing can be ahead of.
   *
   * A comic's chapters are its pages and each one is a whole image, which is
   * why prose used to wait for the manifest here. It no longer does, and the
   * price is exactly one chapter of a fixed-layout book fetched on a guess and
   * thrown away: `fixed` empties this the moment the format is known, and
   * nothing is parsed, set or measured in the meantime. The opening chapter of
   * every reflowed book in the library is worth that. */
  const ahead = useAhead({
    bookId,
    chapter,
    chapters,
    revision,
    fixed,
    lang: manifest?.meta.language ?? null,
    numbered: !inMargin,
    host: rootRef,
  });
  const aheadRef = useRef(ahead);
  aheadRef.current = ahead;

  const { html, text, offsets, marks, all, loading, failed, mark, annotate } = useChapter(
    bookId,
    chapter,
    ahead,
  );

  /* The offscreen setting breaks its lines where the real one will, which means
   * it needs the marks: one carries a reference number into the text. */
  useEffect(() => ahead.remember(all), [ahead, all]);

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

  /* Every leaf the reader lands on, however they reached it: a key, a flick the
   * surface answered by itself, a jump, a voice carrying the page along. It is
   * the one place every turn passes through, which makes it the place to say
   * that the page is in use — a surface that can answer a gesture stops the
   * event before this page ever sees it, so a flick inside a chapter is heard
   * here and nowhere else. */
  const goToPage = useCallback((target: number) => {
    aheadRef.current.hold();
    pageRef.current = target;
    setPage(target);
  }, []);

  /* The reader moved the page themselves. While a rendered voice is reading,
   * the page follows it; a hand on the page is the reader saying they want it,
   * and it stops following until they ask for it back. It is called from the
   * hand-driven turns only — never from the turn the voice itself causes, or
   * the page would take itself away from the voice on the first sentence. */
  const byHand = useCallback(() => narrationRef.current?.unfollow(), []);

  /* A turn the surface ran by itself: a flick across the trackpad, a finger on
   * the glass, a click in the margin. The paginator calls `onPage` only at the
   * moment a gesture commits, and never for a turn the `page` prop asked for,
   * so it is always the reader's own hand — and a hand on the page is them
   * asking it to stop following the voice.
   *
   * It has to be said here because a surface that can answer a gesture stops
   * the event before this page's own handlers ever see it, so a flick inside a
   * chapter never reaches `turn()`, which is where `byHand` used to be said.
   * The scroller keeps plain `goToPage`: its `onPage` is a scroll event and
   * says nothing about whose hand caused the scroll, and a rendered voice
   * carrying the page along would otherwise stop following itself. */
  const byHandToPage = useCallback(
    (target: number) => {
      byHand();
      goToPage(target);
    },
    [byHand, goToPage],
  );

  const stepChapter = useCallback((delta: number) => {
    const next = chapterRef.current + delta;
    if (next < 0 || next >= chaptersRef.current) return;
    // A backward step lands on the last page of what came before; the anchor is
    // clamped to the end of that chapter once it has been laid out.
    anchorRef.current = delta > 0 ? 0 : Number.MAX_SAFE_INTEGER;
    chapterRef.current = next;
    /* Where the chapter has already been set offscreen, the leaf the reader is
     * arriving on is known before they arrive: how many leaves it runs to, and
     * the first character of each. The folio, the strip at the foot and — on a
     * backward step, which lands at the far end of the chapter — the leaf
     * itself are therefore right in the commit that changes the chapter,
     * instead of a frame later when the surface reports its measurement. */
    const laid = aheadRef.current.peek(next)?.laid ?? null;
    if (laid) {
      const leaf = delta > 0 ? 0 : laid.pages - 1;
      pagesRef.current = laid.pages;
      setPages(laid.pages);
      anchorRef.current = laid.bounds[leaf] ?? anchorRef.current;
      pageRef.current = leaf;
      setPage(leaf);
    }
    setChapter(next);
  }, []);

  const turn = useCallback(
    (delta: number) => {
      byHand();
      /* A hand is on the page: nothing is fetched, parsed or measured ahead
       * until it has been still. The preparation is worth having only if it
       * never lands in the middle of the turn it was meant to make free. */
      aheadRef.current.hold();
      const next = pageRef.current + delta;
      if (next < 0) return stepChapter(-1);
      if (next >= pagesRef.current) return stepChapter(1);
      goToPage(next);
    },
    [byHand, goToPage, stepChapter],
  );

  // A jump from the palette or the quotations, arriving while this page is
  // already the one on screen. A different chapter lands through the same
  // anchor the chapter steps use; the same chapter is already measured, so it
  // moves at once.
  useEffect(
    () =>
      onJump((jump) => {
        if (jump.bookId !== bookId) return;
        byHand();
        const target = Math.max(0, Math.min(jump.chapter, chaptersRef.current - 1));
        anchorRef.current = jump.offset;
        if (target !== chapterRef.current) {
          chapterRef.current = target;
          /* A jump into a chapter that has already been set offscreen knows
           * which leaf the offset falls on, because the first character of
           * every leaf of it is written down. */
          const laid = aheadRef.current.peek(target)?.laid ?? null;
          if (laid) {
            pagesRef.current = laid.pages;
            setPages(laid.pages);
            const leaf = leafFor(laid.bounds, jump.offset);
            pageRef.current = leaf;
            setPage(leaf);
          }
          setChapter(target);
          return;
        }
        const at = pager.current?.pageForOffset(jump.offset) ?? 0;
        goToPage(Math.max(0, Math.min(at, pagesRef.current - 1)));
      }),
    [bookId, byHand, goToPage],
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

  /* The two coordinates this page has to hold at once. Built with the rest of
   * the chapter, ahead of the reader arriving at it, and read through a ref by
   * the handlers the rendered voice calls. */
  const offsetsRef = useRef<Offsets | null>(offsets);
  offsetsRef.current = offsets;

  /* The rendered voice. It is asked for on every chapter of every book: the
   * answer is what says whether this chapter has audio, and a chapter that has
   * none simply falls back to the live one. A book still being rendered has
   * some chapters and not others, which is why this is per chapter and not per
   * book. */
  const narration = useNarration({
    bookId: manifest && !fixed ? bookId : null,
    chapter,
    chapters: chaptersRef.current,
    html: loading ? "" : html,
    onChapter: (next) => {
      anchorRef.current = 0;
      chapterRef.current = next;
      setChapter(next);
    },
    onOffset: (spoken) => {
      const at = pager.current?.pageForOffset(toPage(offsetsRef.current, spoken)) ?? 0;
      goToPage(Math.max(0, Math.min(at, pagesRef.current - 1)));
    },
  });

  narrationRef.current = narration;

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

  /** Whichever voice this chapter has: the rendered one where the studio has
   * made it, and the system's own where it has not. One word starts and stops
   * both, because to a reader they are the same errand. */
  const readAloud = useCallback((from: number) => {
    const listen = narrationRef.current;
    const voice = speechRef.current;
    if (listen?.listening) {
      listen.stop();
      return;
    }
    if (voice.speaking) {
      voice.stop();
      return;
    }
    if (listen?.rendered) listen.start(toSpoken(offsetsRef.current, from));
    else if (voice.available) voice.start(from);
  }, []);

  const aloud = useCallback(() => readAloud(anchorRef.current), [readAloud]);

  /** Read aloud from the passage in hand rather than from the top of the page:
   * the reader pointed at where they wanted the voice to begin. A rendered book
   * is seeked to that sentence; an unrendered one is spoken from it. */
  const speakFrom = useCallback((taken: Selected) => {
    const listen = narrationRef.current;
    const voice = speechRef.current;
    // Whichever one is asked for, the other stops. Two voices reading the same
    // book at once out of the same machine is the worst thing this can do, and
    // it is one line to make impossible.
    if (listen?.rendered) {
      if (voice.speaking) voice.stop();
      listen.start(toSpoken(offsetsRef.current, taken.start));
      return;
    }
    if (listen?.listening) listen.stop();
    voice.start(taken.start);
  }, []);

  // What the menu bar asks for that only this page can do.
  useEffect(() => onCommand((command) => command === "speech" && aloud()), [aloud]);

  /* The sentence being spoken is washed in the text itself, through the custom
   * highlight registry — no node is touched, so the offsets everything on this
   * page is measured in cannot move under it.
   *
   * The two voices paint the same registry entry, so they cannot both mark the
   * page, and each is asked in its own coordinate: the rendered voice's span is
   * an offset into the collapsed text and is washed by `markNarrated`, the live
   * voice's into the surface's own and by `markSpoken`. Where nothing is
   * speaking, `markSpoken` with no sentence is what takes the wash off. */
  const listening = narration.rendered && narration.listening;

  useEffect(() => {
    const flow = rootRef.current?.querySelector<HTMLElement>(".reader__flow") ?? null;
    if (listening) markNarrated(flow, narration.sentence);
    else markSpoken(flow, speech.sentence);
  }, [listening, narration.sentence, speech.sentence]);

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
          byHand();
          goToPage(0);
          break;
        case "End":
          byHand();
          goToPage(Math.max(0, pagesRef.current - 1));
          break;
        default:
          return;
      }
      event.preventDefault();
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [turn, byHand, goToPage, go, fixed]);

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
      /* Every event of the gesture, not only the one that commits a turn: the
       * travel before the threshold is as much the reader's hand as the turn
       * is, and nothing may be prepared underneath it. */
      aheadRef.current.hold();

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
      aheadRef.current.hold();
      from = event.button === 0 ? { x: event.clientX, y: event.clientY } : null;
    };

    /* A hand still on the page — dragging across a passage, carrying a turn —
     * is a gesture for as long as it lasts, which is longer than the pause a
     * press starts. A pointer merely moving over the page is not. */
    const onPointerMove = (event: PointerEvent) => {
      if (event.buttons !== 0) aheadRef.current.hold();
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
    document.addEventListener("pointermove", onPointerMove, { passive: true });
    document.addEventListener("pointerup", onPointerUp);
    return () => {
      document.removeEventListener("pointerdown", onPointerDown);
      document.removeEventListener("pointermove", onPointerMove);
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
          label={nameOf(loading ? "" : text, anchor)}
          onChange={setKept}
        />

        {failed ? (
          <p className="reader__notice">{t("reader.chapterFailed")}</p>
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
            onPage={settings.flow === "scroll" ? goToPage : byHandToPage}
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
          * set it in.
          *
          * One component draws both voices. Given a rendered reading it sets
          * its own line — the sentence, and the words that pause it, step it,
          * slow it and sleep to it; given none it stands aside for the live
          * voice's shorter line, which is the fallback stated in its own
          * documentation. */}
        {listening || speech.speaking ? (
          <Listening
            narration={narration}
            speech={speech.available ? speech : undefined}
            lang={manifest?.meta.language ?? null}
          />
        ) : (
          !inMargin &&
          marginalia.length > 0 && <Marginalia notes={marginalia} collapsed onNote={annotate} />
        )}

        {!inMargin && footnote && (
          <Footnote note={footnote.note} onDismiss={() => setFootnote(null)} />
        )}

        <Furniture
          bookId={bookId}
          aloud={narration.listening || speech.speaking}
          onAloud={narration.rendered || speech.available ? aloud : undefined}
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
            onSpeak={narration.rendered || speech.available ? speakFrom : undefined}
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

/** The last leaf that begins at or before this character, over a table of leaf
 * beginnings the chapter was measured into offscreen. The surface answers the
 * same question over its own table once it has the chapter; this is the same
 * answer, one commit earlier. */
function leafFor(bounds: readonly number[], offset: number): number {
  let lo = 0;
  let hi = bounds.length - 1;
  if (hi <= 0) return 0;
  while (lo < hi) {
    const mid = (lo + hi + 1) >> 1;
    if ((bounds[mid] ?? 0) <= offset) lo = mid;
    else hi = mid - 1;
  }
  return lo;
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

/* ---- The two coordinates -------------------------------------------------
 *
 * A position in a chapter is a character offset, and the product counts those
 * characters two ways: the reading surfaces count the chapter's text nodes as
 * they stand, whitespace and all, and the engine counts them collapsed. The
 * table that translates between the two is built with the rest of the chapter,
 * before the reader arrives at it, in hooks/useAhead.ts — which is where the
 * whole of that reasoning is written out. These two are its readings, and they
 * are lookups. */

/** A surface offset in the engine's coordinate. */
function toSpoken(offsets: Offsets | null, offset: number): number {
  const table = offsets?.spoken;
  if (!table || table.length === 0) return offset;
  const at = Math.max(0, Math.min(Math.round(offset), table.length - 1));
  return table[at] ?? 0;
}

/** An engine offset in the surface's coordinate. */
function toPage(offsets: Offsets | null, offset: number): number {
  const table = offsets?.page;
  if (!table || table.length === 0) return offset;
  const at = Math.max(0, Math.min(Math.round(offset), table.length - 1));
  return table[at] ?? 0;
}

/** The first words of a page, which is what a place kept there is called. */
function nameOf(text: string, offset: number): string {
  const words = text.slice(offset, offset + LABEL * 2).replace(/\s+/g, " ").trim();
  if (words.length <= LABEL) return words;
  const cut = words.lastIndexOf(" ", LABEL);
  return `${words.slice(0, cut > 0 ? cut : LABEL).trimEnd()}…`;
}
