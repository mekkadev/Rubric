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

const DWELL = 2_000;
const PROGRESS_INTERVAL = 2_000;
const LOG_INTERVAL = 60_000;
/** About two hundred words a minute, for the folio's estimate. */
const CHARS_PER_MINUTE = 1_000;
const SWIPE = 42;
const GESTURE_END = 140;
/** A vertical delta at least this large is a mouse wheel, not a trackpad. */
const NOTCH = 40;
const NOTCH_REST = 90;
const DRAG_SLOP = 6;
const TURN_ZONE = 0.28;
const MARGIN_EMS = 13;
const LABEL = 60;

const FIXED: readonly Format[] = ["pdf", "cbz"];

/* `.reader` must measure exactly the paper the page has: the paginator reads
 * the room for a second column off that element, so the contents column stands
 * beside it and never inside it. */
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
  const narrationRef = useRef<NarrationState | null>(null);

  const format = manifest?.format ?? null;
  const fixed = format !== null && FIXED.includes(format);
  const chapters = manifest ? Math.max(1, manifest.chapter_lengths.length) : 1;
  const revision = revisionOf(settings);
  const inMargin = settings.notes === "margin" && !collapsed;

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

  /* The offscreen setting breaks its lines where the real one will, so it needs
   * the marks: one carries a reference number into the text. */
  useEffect(() => ahead.remember(all), [ahead, all]);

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
    aheadRef.current.hold();
    pageRef.current = target;
    setPage(target);
  }, []);

  /* Call only from hand-driven turns, never from the turn the voice itself
   * causes, or the page takes itself away from the voice on the first
   * sentence. */
  const byHand = useCallback(() => narrationRef.current?.unfollow(), []);

  /* The paginator calls `onPage` only when a gesture commits, so it is always
   * the reader's hand. The scroller keeps plain `goToPage`: its `onPage` is a
   * scroll event and says nothing about whose hand caused the scroll. */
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
      aheadRef.current.hold();
      const next = pageRef.current + delta;
      if (next < 0) return stepChapter(-1);
      if (next >= pagesRef.current) return stepChapter(1);
      goToPage(next);
    },
    [byHand, goToPage, stepChapter],
  );

  useEffect(
    () =>
      onJump((jump) => {
        if (jump.bookId !== bookId) return;
        byHand();
        const target = Math.max(0, Math.min(jump.chapter, chaptersRef.current - 1));
        anchorRef.current = jump.offset;
        if (target !== chapterRef.current) {
          chapterRef.current = target;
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

  // The page is remembered as the offset of its first character, so a reflow
  // can put the reader back on the same sentence.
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

  /* A PDF counts pages, not characters: the page is the whole position. Wired
   * to PdfPages only — a comic saves its own, because the engine models each of
   * its images as a chapter and two writers would fight over the same row. */
  const onSheet = useCallback((at: number, count: number) => {
    const id = manifestRef.current?.id;
    if (!id || count <= 0) return;
    const now = Date.now();
    if (now - savedAt.current < PROGRESS_INTERVAL) return;
    savedAt.current = now;
    write(id, 0, at, { percent: (at + 1) / count });
  }, []);

  /* Reading time is banked only while the window is in front: a reader who left
   * the book open and went to lunch did not read for an hour. */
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

  const offsetsRef = useRef<Offsets | null>(offsets);
  offsetsRef.current = offsets;

  /* Per chapter, not per book: a book still being rendered has audio for some
   * chapters and not others, and one without falls back to the live voice. */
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

  const keep = useCallback(
    (taken: Selected, ink: MarkerInk) => {
      void mark(taken.start, taken.end, taken.text, ink);
      window.getSelection()?.removeAllRanges();
    },
    [mark],
  );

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

  /** Start or stop whichever voice this chapter has: the rendered one where the
   * studio has made it, the system's own where it has not. */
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

  /** Read aloud from the passage in hand rather than from the top of the page. */
  const speakFrom = useCallback((taken: Selected) => {
    const listen = narrationRef.current;
    const voice = speechRef.current;
    // Whichever one is asked for, the other stops: the two voices must never
    // read at once.
    if (listen?.rendered) {
      if (voice.speaking) voice.stop();
      listen.start(toSpoken(offsetsRef.current, taken.start));
      return;
    }
    if (listen?.listening) listen.stop();
    voice.start(taken.start);
  }, []);

  useEffect(() => onCommand((command) => command === "speech" && aloud()), [aloud]);

  /* The spoken sentence is washed through the custom highlight registry, so no
   * node is touched and the offsets this page measures in cannot move. Each
   * voice is asked in its own coordinate: `markNarrated` takes an offset into
   * the collapsed text, `markSpoken` one into the surface's own. `markSpoken`
   * with no sentence is what takes the wash off. */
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
      // A fixed-layout surface binds its own keys and answers every one of
      // these itself. Two handlers would turn two pages.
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

  // The trackpad and the wheel are the same event with different shapes. A
  // trackpad sends a long stream of small deltas, mostly horizontal, and needs
  // a distance threshold and a rest before it will turn again — otherwise one
  // flick pages through half a chapter. A wheel sends a few large deltas,
  // vertical, and each notch is expected to be a page.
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
      aheadRef.current.hold();

      // `deltaMode` other than 0, or a large pixel jump, is a real wheel; a
      // trackpad's pixel deltas arrive small and continuous.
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

  // The side buttons of a mouse: browsers number them 3 (back) and 4 (forward).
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

  /* Only a reference inside this chapter can be resolved: `res:` names a
   * chapter by an id the manifest does not carry, so a reference into another
   * chapter has nothing to load and does nothing. */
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
  useEffect(() => {
    if (fixed) return;
    let from: { x: number; y: number } | null = null;

    const onPointerDown = (event: PointerEvent) => {
      aheadRef.current.hold();
      from = event.button === 0 ? { x: event.clientX, y: event.clientY } : null;
    };

    const onPointerMove = (event: PointerEvent) => {
      if (event.buttons !== 0) aheadRef.current.hold();
    };

    const onPointerUp = (event: PointerEvent) => {
      const target = event.target;
      // A press inside the passage's own controls is about the passage, never
      // about the page.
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
      // Only presses inside `.reader` turn: the contents stand beside it.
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
    // With no margin left the note is set at the foot of the page by the
    // Footnote component instead; it must not also appear in the apparatus.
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

  /* A landmark, like every other view has. This is the one a reader spends
   * hours inside, and it was the only screen a screen reader could not jump
   * to. Nothing that carries its own `main` is rendered below here: the
   * palette and the sheets are siblings of this, in App. */
  return (
    <main className="reading">
      <style>{PAGE}</style>
      <style>{inks}</style>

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

        {/* One row, one thing at a time: the voice's line while it is reading,
          * otherwise the apparatus for a page with no margin to set it in. */}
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

        {/* Placed in the page's own coordinates, so it must stay inside
          * `.reader` and not beside it. */}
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
    </main>
  );
}

const MARKER: Readonly<Record<MarkerInk, string>> = {
  rubric: "var(--ink-rubric)",
  ochre: "var(--ink-ochre)",
  verdigris: "var(--ink-verdigris)",
  azure: "var(--ink-azure)",
};

/* One CSS rule per mark that is not in the vermilion — the stylesheet already
 * washes them all in that. It has to be CSS rather than a style on the element:
 * the surface rebuilds the `<mark>` elements on every re-setting of the type,
 * and a rule survives that. 14% is the wash strength used product-wide. An id
 * that is not a plain name is skipped rather than written into a selector. */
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

function present(): boolean {
  return document.hasFocus() && !document.hidden;
}

/** Everything that changes where a line breaks, joined into a cache key. */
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
 * beginnings the chapter was measured into offscreen. */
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

/* Two coordinates. The reading surfaces count a chapter's text nodes as they
 * stand, whitespace and all; the engine counts them collapsed, by
 * core/src/sanitize.rs::text_of. The translation tables are built in
 * hooks/useAhead.ts. Nothing may hand a position from one voice to the other
 * without going through these two lookups. */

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
