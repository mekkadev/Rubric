/* The next chapter, ready before the reader asks for it.
 *
 * A chapter boundary used to be the one place in the book where the reader
 * waited. Everywhere else a turn is a transform: the leaf is already set, the
 * type is already measured, and the page moves on the compositor. At the end of
 * a chapter the same gesture asked the engine for prose that had not been
 * fetched, parsed the two coordinate tables out of it, put it in the flow and
 * measured it — all of it in the task that was supposed to be moving the paper.
 *
 * So it is done early, and it is done when nothing else is happening.
 *
 * WHAT IS PREPARED, AND WHEN
 *
 * Three things, in this order of urgency: the chapter in hand, the one after
 * it, the one before it. For each of them, in three steps that can be taken
 * separately because each is expensive on its own:
 *
 *   fetch    the engine's sanitised HTML for the chapter
 *   parse    the visible text, and the table that translates between the
 *            surface's character offsets and the engine's — a walk of every
 *            character in the chapter, which is the most expensive thing the
 *            reading page does that is not layout
 *   lay out  the chapter set offscreen at exactly the measure the page is set
 *            at, so that how many leaves it runs to, and the first character of
 *            each, are known before the reader arrives
 *
 * Every step but the first fetch of the chapter in hand happens in an idle
 * callback — `requestIdleCallback` where the engine has it, a timer where it
 * does not — and none of them happens while a hand is on the page. The reading
 * page calls `hold()` from every gesture it has; a fetch then waits QUIET and
 * the two steps that cost main thread wait REST, for the reasons written over
 * those two figures. A prefetch that lands in the middle of a flick is worse
 * than no prefetch, and it was measurably worse.
 *
 * One idle callback does one step. A quiet page hands out fifty millisecond
 * deadlines and taking them is how a prefetch becomes a stall.
 *
 * THE FIRST CHAPTER IS ITS OWN CASE
 *
 * It is the one the reader always waits for, and nothing can be prefetched
 * before it. So it is asked for the moment the book is chosen — this hook is
 * given the book's id by the reading page as soon as that page exists, ahead of
 * the manifest, and the fetch for the opening chapter is the one fetch here
 * that does not wait for an idle moment. When the manifest arrives and says the
 * reader left off somewhere else, that chapter is fetched the same way, and the
 * opening one falls out of the cache by the rule below.
 *
 * THE OFFSCREEN SETTING
 *
 * One container, hung inside the reading page so that it inherits the page's
 * own typography to the pixel, holding one chapter at a time:
 *
 *   position: absolute   out of the page's grid, so it places nothing
 *   visibility: hidden   laid out, never painted
 *   contain: layout      its layout is its own: measuring inside it does not
 *     paint style        invalidate the page, and the page does not invalidate
 *                        it — which is what makes a probe here cost a fraction
 *                        of a probe on the live strip
 *   content-visibility   `visible` for the one pass that measures it, `hidden`
 *                        for the whole of the rest of its life, which drops its
 *                        style, layout and paint from every frame after that
 *
 * It is measured once, in slices bounded by PROBES, and then left alone.
 *
 * WHAT IS KEPT
 *
 * Three chapters — the one in hand and its two neighbours — keyed by the book,
 * the chapter, and the revision the paginator itself measures against: the
 * face, the size, the measure and the leading, together with the column
 * geometry those resolve to. A reader who changes any of them has invalidated
 * every break offset in the cache, and the cache says so rather than serving
 * numbers from the old setting. Prose survives that; only the setting is thrown
 * away. Three is the bound because a book is not three chapters long: a
 * thousand-chapter Bible with every chapter parsed and laid out is a library
 * held in memory to save a fetch nobody asked for.
 */

import { useCallback, useEffect, useMemo, useRef, useState, type RefObject } from "react";
import { applyMarks, buildMap, rectFor, type TextMap } from "../components/Paginator";
import { api } from "../lib/ipc";
import type { Highlight } from "../types";

/** Chapters kept at once: the one in hand and its two neighbours. */
const KEEP = 3;
/* A hand on the page stops the work, and the two kinds of work here are not
 * owed the same pause.
 *
 * A fetch is a promise: the engine answers off this thread, and what lands on
 * it is a string being put into a map. It needs only to be out of the way of
 * the gesture that asked for it, so it waits for the turn's own ending — the
 * pause the reading page and the turn engine both read as the end of a
 * two-finger gesture, with the spring's settle after it.
 *
 * A parse and an offscreen setting are milliseconds of main thread each. A
 * reader flicking through a chapter twice a second is not idle between the
 * flicks, whatever requestIdleCallback says: work laid in those gaps is work
 * laid between the hand and the glass, and measured as dropped frames in
 * exactly that scenario. Those wait for a rest rather than a pause. A reader who
 * never rests never has a chapter prepared and pays at the boundary what they
 * pay today, which is the right way round: the preparation is a gift of the
 * quiet, and there was no quiet. */
const QUIET = 400;
const REST = 700;
/** An idle callback that never comes is not an excuse: ask for one, and take it
 * by timeout if the machine stays busy. */
const IDLE_TIMEOUT = 1_500;
/** Where there is no requestIdleCallback, a plain timer stands in. Long enough
 * that it lands after the frames a turn is made of. */
const IDLE_DELAY = 300;
/** Milliseconds of an idle slice this will use before yielding, when the engine
 * tells us how much there is. */
const SLICE = 6;
/** Probes one slice of the offscreen measurement may make. Each is one range
 * box inside a contained, hidden subtree whose layout is already clean — forty
 * of them measured 0.6ms on the machine this was built on, against 6.7ms for
 * the first one, which is the chapter's layout itself — so the budget is about
 * yielding often, not about the cost of a probe. */
const PROBES = 16;
/** Steps of a leaf's search between two forced bisections; mirrors the constant
 * of the same name in components/Paginator.tsx. */
const BISECT_EVERY = 3;

/* ---- The two coordinates -------------------------------------------------
 *
 * A position in a chapter is a character offset, and the product counts those
 * characters two ways.
 *
 * The reading surfaces — and therefore the anchor, every mark, every place kept
 * and every selection — count the chapter's text nodes as they stand,
 * whitespace and all: `Paginator.buildMap` concatenates them and measures
 * against that string. The engine counts by `core/src/sanitize.rs::text_of`,
 * which collapses every run of ASCII whitespace to one space and treats a block
 * boundary as whitespace; the narration's timings, and so the sentence the
 * rendered voice is speaking, are written in that one.
 *
 * The two agree at the start of a chapter and drift apart by one character for
 * every whitespace character the collapse threw away — which in a chapter set
 * with indented markup is hundreds, so a position handed across untranslated
 * lands paragraphs from where it was meant to. This is the translation, built
 * by walking the chapter's own markup the way each of them walks it.
 *
 * It is built here rather than on the reading page because it is the second
 * most expensive thing a chapter costs — a pass over every character of it,
 * twice into arrays as long as the chapter — and the whole point of this file
 * is that a chapter's costs are paid before the reader arrives at it. */
export interface Offsets {
  /** For each surface offset, the engine offset at the same place. */
  spoken: number[];
  /** For each engine offset, the surface offset at the same place. */
  page: number[];
}

/** What the offscreen setting found. Only ever read when its `stamp` is the
 * setting the page is at now. */
export interface Laid {
  /** The revision and the column geometry this was measured at. */
  stamp: string;
  /** Pages set on one leaf: two on a spread, one otherwise. */
  leaves: number;
  /** Pages the chapter runs to. */
  columns: number;
  /** Leaves the chapter runs to — what a turn steps through. */
  pages: number;
  /** First character of each leaf. */
  bounds: number[];
}

/** Everything known about one chapter. */
export interface Ready {
  chapter: number;
  /** The chapter's prose, or "" until the engine has answered. */
  html: string;
  /** The engine has answered, one way or the other. */
  done: boolean;
  /** It refused, or there was nothing there. */
  failed: boolean;
  /** The chapter's visible text, in the surfaces' own coordinate. */
  text: string;
  /** The translation between the two coordinates. */
  offsets: Offsets | null;
  /** The offscreen setting, at the setting stamped on it. */
  laid: Laid | null;
}

export interface Ahead {
  /** Everything known about a chapter now, without waiting for anything. Null
   * where the chapter has not been asked for at all. */
  peek(chapter: number): Ready | null;
  /** A hand is on the page. Nothing is fetched, parsed or measured until it has
   * been still for QUIET. Called from every gesture the reading page has. */
  hold(): void;
  /** The book's marks, so that the offscreen setting breaks its lines where the
   * real one will — a reference number in the text moves them. */
  remember(marks: readonly Highlight[]): void;
}

export interface AheadOptions {
  /** The book, from the moment it is chosen — not from the manifest. */
  bookId: string | null;
  /** The chapter the reader is on. */
  chapter: number;
  /** How many the book has; 1 until the manifest says otherwise. */
  chapters: number;
  /** The paginator's own revision: face, size, measure, leading. */
  revision: string;
  /** A fixed-layout book — a scanned PDF, a comic — has no prose to prepare,
   * and its chapters are whole pictures that must not be fetched on a guess. */
  fixed: boolean;
  /** The book's language, so the offscreen setting hyphenates as the page does. */
  lang: string | null;
  /** Marks carry a reference number in the text, which moves a line break. */
  numbered: boolean;
  /** The reading page, which the offscreen container hangs inside so that it
   * inherits the face, the size and the leading rather than guessing them. */
  host: RefObject<HTMLElement | null>;
}

interface Entry extends Ready {
  fetching: boolean;
  /** The parse has been done, so a null `offsets` means the chapter has none. */
  parsed: boolean;
  /** The offscreen pass in progress, across idle slices. */
  pass: Pass | null;
}

/** The column geometry the page is set at, read off the paginator's own inline
 * styles — which are values it has already computed and written, so reading
 * them costs no layout. */
interface Setting {
  width: number;
  height: number;
  gap: number;
  leaves: number;
  stamp: string;
}

interface Pass {
  stamp: string;
  setting: Setting;
  map: TextMap;
  total: number;
  /** The strip's own left edge, re-read at the head of every slice. */
  origin: number;
  /** −1 until the last character has been asked where it is. */
  columns: number;
  pages: number;
  bounds: number[];
  /** The next leaf to resolve. */
  leaf: number;
  previous: number;
  stride: number;
  probes: number;
}

interface Store {
  bookId: string | null;
  chapter: number;
  chapters: number;
  stamp: string;
  fixed: boolean;
  lang: string | null;
  numbered: boolean;
  marks: readonly Highlight[];
  entries: Map<number, Entry>;
  /** When the reader's hand was last on the page. */
  held: number;
  timer: number;
  idle: number;
  idleIsTimer: boolean;
  box: HTMLDivElement | null;
  flow: HTMLDivElement | null;
  /** The chapter standing in the container, if any. */
  holding: number | null;
  host: RefObject<HTMLElement | null>;
  disposed: boolean;
  bump: () => void;
}

export function useAhead(options: AheadOptions): Ahead {
  const { bookId, chapter, chapters, revision, fixed, lang, numbered, host } = options;
  const [, tick] = useState(0);
  const storeRef = useRef<Store | null>(null);
  if (storeRef.current === null) {
    storeRef.current = {
      bookId: null,
      chapter: 0,
      chapters: 1,
      stamp: "",
      fixed: false,
      lang: null,
      numbered: false,
      marks: [],
      entries: new Map(),
      held: 0,
      timer: 0,
      idle: 0,
      idleIsTimer: false,
      box: null,
      flow: null,
      holding: null,
      host,
      disposed: false,
      bump: () => tick((n) => n + 1),
    };
  }
  const store = storeRef.current;
  store.host = host;
  store.lang = lang;
  store.numbered = numbered;

  /* What the reader is on, and what the page is set at. Everything this hook
   * does afterwards is decided from these three. */
  useEffect(() => {
    // A development double-mount tears this down and sets it up again against
    // the same store; a hook that stayed disposed would prepare nothing.
    store.disposed = false;
    if (store.bookId !== bookId) {
      forget(store);
      store.bookId = bookId;
    }
    store.chapter = chapter;
    store.chapters = Math.max(1, chapters);
    store.fixed = fixed;
    if (fixed) {
      forget(store);
      return;
    }
    /* A change of face, size, measure or leading is a change of every break
     * offset in the cache. The prose stands; the setting does not. */
    if (store.stamp !== revision) {
      store.stamp = revision;
      for (const entry of store.entries.values()) {
        entry.laid = null;
        entry.pass = null;
      }
    }
    trim(store);
    /* The chapter in hand is the one the reader is waiting for, and it is the
     * only fetch here that does not wait for an idle moment. On the first
     * render of a book this is the opening chapter, asked for before the
     * manifest has been anywhere near the page. */
    want(store, store.chapter, true);
    pump(store);
  }, [store, bookId, chapter, chapters, revision, fixed]);

  useEffect(() => {
    return () => {
      store.disposed = true;
      stopWork(store);
      store.box?.remove();
      store.box = null;
      store.flow = null;
      store.entries.clear();
    };
  }, [store]);

  const peek = useCallback(
    (at: number): Ready | null => {
      const entry = store.entries.get(at);
      if (!entry) return null;
      /* The parse is done ahead for a chapter the reader has not reached. For
       * the one they are on — the first of a book, or one they jumped to — it
       * is done here, once, which is no worse than the page doing it itself and
       * is what makes this a cache rather than a gamble. */
      if (!entry.parsed && entry.done && entry.html) parse(entry);
      /* A window resized under a setting that was measured before it is not a
       * setting: the offsets in it are the old column's. Reading the paginator's
       * own inline styles to check costs no layout. */
      if (entry.laid) {
        const setting = settingOf(store);
        if (setting && setting.stamp !== entry.laid.stamp) {
          entry.laid = null;
          entry.pass = null;
          pump(store);
        }
      }
      return entry;
    },
    [store],
  );

  const hold = useCallback(() => {
    store.held = Date.now();
    stopWork(store);
    pump(store);
  }, [store]);

  const remember = useCallback(
    (marks: readonly Highlight[]) => {
      if (store.marks === marks) return;
      store.marks = marks;
      /* A mark changes where a line breaks — it carries a reference number into
       * the text — so a setting measured without it is not this page's. */
      for (const entry of store.entries.values()) {
        entry.laid = null;
        entry.pass = null;
      }
      pump(store);
    },
    [store],
  );

  /* One handle for the life of the hook: the reading page holds it in a ref and
   * hands it to effects, and a new object every render would be a new
   * dependency every render. */
  return useMemo(() => ({ peek, hold, remember }), [peek, hold, remember]);
}

/* ---- The queue ----------------------------------------------------------- */

/** The chapters worth keeping: the one in hand and its two neighbours. */
function windowOf(store: Store): number[] {
  const wanted: number[] = [store.chapter];
  if (store.chapter + 1 < store.chapters) wanted.push(store.chapter + 1);
  if (store.chapter - 1 >= 0) wanted.push(store.chapter - 1);
  return wanted.slice(0, KEEP);
}

/** Anything outside that window goes, whatever it cost to make. */
function trim(store: Store): void {
  const keep = new Set(windowOf(store));
  for (const at of [...store.entries.keys()]) {
    if (!keep.has(at)) store.entries.delete(at);
  }
}

function want(store: Store, at: number, now: boolean): Entry {
  let entry = store.entries.get(at);
  if (!entry) {
    entry = {
      chapter: at,
      html: "",
      done: false,
      failed: false,
      text: "",
      offsets: null,
      laid: null,
      fetching: false,
      parsed: false,
      pass: null,
    };
    store.entries.set(at, entry);
  }
  if (now && !entry.done && !entry.fetching) fetch(store, entry);
  return entry;
}

function fetch(store: Store, entry: Entry): void {
  const bookId = store.bookId;
  if (!bookId || store.fixed) return;
  entry.fetching = true;
  const at = entry.chapter;
  void api()
    .then((engine) => engine.chapterHtml(bookId, at))
    .then((html) => {
      if (store.disposed || store.bookId !== bookId) return;
      const current = store.entries.get(at);
      if (current !== entry) return;
      entry.html = html;
      entry.done = true;
      entry.fetching = false;
      // Only the chapter the page is showing is worth a render; a neighbour
      // arriving must not re-render the reading page for nothing.
      if (at === store.chapter) store.bump();
      pump(store);
    })
    .catch(() => {
      if (store.disposed || store.bookId !== bookId) return;
      entry.done = true;
      entry.failed = true;
      entry.fetching = false;
      if (at === store.chapter) store.bump();
      pump(store);
    });
}

/** What one step found: nothing left to do, something done, or something to do
 * that is owed a longer quiet than the page has had. */
type Step = "done" | "worked" | "waiting";

/** One step of the next thing worth doing, in the order the reader will need
 * it. `rested` says whether the page has been still long enough for the work
 * that costs main thread, as against the work that only starts a promise. */
function step(store: Store, rested: boolean): Step {
  if (!store.bookId || store.fixed) return "done";
  const wanted = windowOf(store);
  let waiting = false;

  // Prose first, for all three, before anything is parsed or measured: the
  // reader can be handed a chapter that has not been laid out, and cannot be
  // handed one that has not arrived.
  for (const at of wanted) {
    const entry = want(store, at, false);
    if (!entry.done) {
      if (!entry.fetching) fetch(store, entry);
      continue;
    }
    if (!entry.parsed && entry.html) {
      if (!rested) {
        waiting = true;
        continue;
      }
      parse(entry);
      return "worked";
    }
  }

  // Then the setting, for the chapter the reader is walking towards. One
  // chapter is laid out offscreen at a time, and it is always the next one:
  // the one in hand is already set on the page, and the one behind is a step
  // the reader takes far less often than the step forward.
  const next = store.chapter + 1;
  if (next < store.chapters) {
    const entry = store.entries.get(next);
    if (entry && entry.done && !entry.failed && !entry.laid) {
      if (!rested) return "waiting";
      return lay(store, entry) ? "worked" : "done";
    }
  }
  return waiting ? "waiting" : "done";
}

/* ---- Idle, and only idle -------------------------------------------------- */

/** Wait this long, then look again. Used for both pauses. */
function later(store: Store, wait: number): void {
  store.timer = window.setTimeout(() => {
    store.timer = 0;
    pump(store);
  }, Math.max(1, wait));
}

function pump(store: Store): void {
  if (store.disposed || store.idle !== 0 || store.timer !== 0) return;
  if (!store.bookId || store.fixed) return;
  const wait = store.held + QUIET - Date.now();
  if (wait > 0) {
    later(store, wait);
    return;
  }
  const run = (deadline: IdleDeadline) => {
    store.idle = 0;
    if (store.disposed) return;
    const since = Date.now() - store.held;
    if (since < QUIET) {
      pump(store);
      return;
    }
    /* One step, and one only.
     *
     * An idle callback on a quiet page is handed as much as fifty milliseconds,
     * and taking it is the mistake: the work then arrives as one fifty
     * millisecond task, which is a long animation frame and a frame the reader
     * did not get, whatever the browser said about being idle. Every step here
     * is sized to cost single-figure milliseconds on its own, so a slice is a
     * step and the rest waits for the next callback. */
    if (!deadline.didTimeout && deadline.timeRemaining() < SLICE) {
      pump(store);
      return;
    }
    const found = step(store, since >= REST);
    if (found === "worked") pump(store);
    // Work that is owed a rest the page has not had yet: come back when it has.
    else if (found === "waiting") later(store, store.held + REST - Date.now());
  };
  if (typeof window.requestIdleCallback === "function") {
    store.idleIsTimer = false;
    store.idle = window.requestIdleCallback(run, { timeout: IDLE_TIMEOUT });
  } else {
    store.idleIsTimer = true;
    store.idle = window.setTimeout(() => {
      run({ didTimeout: true, timeRemaining: () => SLICE });
    }, IDLE_DELAY);
  }
}

function stopWork(store: Store): void {
  if (store.timer !== 0) {
    window.clearTimeout(store.timer);
    store.timer = 0;
  }
  if (store.idle !== 0) {
    if (store.idleIsTimer) window.clearTimeout(store.idle);
    else if (typeof window.cancelIdleCallback === "function") window.cancelIdleCallback(store.idle);
    store.idle = 0;
  }
}

function forget(store: Store): void {
  stopWork(store);
  store.entries.clear();
  if (store.flow) store.flow.innerHTML = "";
  if (store.box) store.box.style.contentVisibility = "hidden";
  store.holding = null;
}

/* ---- The parse ------------------------------------------------------------ */

function parse(entry: Entry): void {
  entry.text = textOf(entry.html);
  entry.offsets = offsetsOf(entry.html);
  entry.parsed = true;
}

/* ---- The offscreen setting ------------------------------------------------ */

/** The column geometry the page is set at. Every value here was computed and
 * written by the paginator's own measurement; reading an inline style, or a
 * data attribute, asks the engine for nothing. */
function settingOf(store: Store): Setting | null {
  const host = store.host.current;
  const frame = host?.querySelector<HTMLElement>(".reader__frame") ?? null;
  const flow = frame?.querySelector<HTMLElement>(".reader__flow") ?? null;
  if (!flow) return null;
  const width = parseFloat(flow.style.width);
  const height = parseFloat(flow.style.height);
  const gap = parseFloat(flow.style.columnGap);
  if (!(width > 0) || !(height > 0) || !(gap >= 0)) return null;
  const leaves = frame?.dataset.spread === "true" ? 2 : 1;
  return {
    width,
    height,
    gap,
    leaves,
    stamp: `${store.stamp}|${width}|${gap}|${height}|${leaves}`,
  };
}

/** The container: made once, and holding one chapter at a time. */
function container(store: Store): HTMLDivElement | null {
  const host = store.host.current;
  if (!host) return null;
  if (store.box && store.box.parentElement === host) return store.flow;
  store.box?.remove();
  const box = document.createElement("div");
  box.className = "reader__ahead";
  box.setAttribute("aria-hidden", "true");
  /* Out of the page's grid, laid out, never painted, and contained: a probe
   * inside it neither reads nor dirties anything the reader can see. It is
   * appended last so that the page's own `.reader__flow` is still the first one
   * a document-order query finds. */
  box.style.cssText =
    "position:absolute;top:0;left:0;overflow:hidden;z-index:-1;" +
    "visibility:hidden;pointer-events:none;contain:layout paint style;";
  const flow = document.createElement("div");
  flow.className = "reader__flow";
  box.appendChild(flow);
  host.appendChild(box);
  store.box = box;
  store.flow = flow;
  return flow;
}

/** One slice of the offscreen measurement. True while there is more to do. */
function lay(store: Store, entry: Entry): boolean {
  const setting = settingOf(store);
  if (!setting) return false;
  const flow = container(store);
  const box = store.box;
  if (!flow || !box) return false;

  /* One container holds one chapter, so a pass is only resumable while the
   * chapter it belongs to is the one still standing in it. A reader who moved
   * on mid-pass left a text map pointing at nodes that are no longer there. */
  if (!entry.pass || entry.pass.stamp !== setting.stamp || store.holding !== entry.chapter) {
    /* Setting the chapter is a slice of its own: the innerHTML, the marks and
     * the text map are together as expensive as the measurement that follows,
     * and doing both in one idle callback is how a prefetch becomes a stall. */
    store.holding = entry.chapter;
    box.style.contentVisibility = "visible";
    flow.lang = store.lang ?? "";
    flow.style.width = `${setting.width}px`;
    flow.style.height = `${setting.height}px`;
    flow.style.columnWidth = `${setting.width}px`;
    flow.style.columnGap = `${setting.gap}px`;
    flow.innerHTML = entry.html;
    applyMarks(flow, marksIn(store.marks, entry.chapter), store.numbered);
    const map = buildMap(flow);
    entry.pass = {
      stamp: setting.stamp,
      setting,
      map,
      total: map.text.length,
      origin: 0,
      columns: -1,
      pages: 1,
      bounds: [0],
      leaf: 1,
      previous: 0,
      stride: 8,
      probes: 0,
    };
    return true;
  }

  const pass = entry.pass;
  pass.probes = 0;
  /* One read of the strip's own box serves the whole slice: the strip does not
   * move under it, and everything below is a difference against this origin. */
  pass.origin = flow.getBoundingClientRect().left;

  if (pass.columns < 0) {
    const { leaves } = pass.setting;
    if (pass.total === 0) {
      pass.columns = 1;
      pass.pages = 1;
    } else {
      pass.columns = Math.max(1, columnOf(pass, pass.total - 1) + 1);
      pass.pages = Math.max(1, Math.ceil(pass.columns / leaves));
    }
    pass.bounds = new Array<number>(pass.pages).fill(0);
    pass.stride = Math.max(
      8,
      Math.ceil((pass.total / Math.max(1, pass.columns)) * pass.setting.leaves),
    );
    if (pass.pages > 1) return true;
  }

  while (pass.leaf < pass.pages) {
    if (pass.probes >= PROBES) return true;
    const found = leafStart(pass, pass.leaf);
    pass.bounds[pass.leaf] = found;
    pass.stride = Math.max(8, Math.round((found - pass.previous + pass.stride) / 2));
    pass.previous = found;
    pass.leaf += 1;
  }

  entry.laid = {
    stamp: pass.stamp,
    leaves: pass.setting.leaves,
    columns: pass.columns,
    pages: pass.pages,
    bounds: pass.bounds,
  };
  entry.pass = null;
  /* Measured once, and now left alone: with its contents skipped, the container
   * costs nothing in style, layout or paint for the rest of its life. */
  box.style.contentVisibility = "hidden";
  return false;
}

/** Which column a character sits in, against the strip's own left edge. */
function columnOf(pass: Pass, offset: number): number {
  pass.probes += 1;
  const rect = rectFor(pass.map, Math.max(0, Math.min(offset, pass.total - 1)));
  const unit = pass.setting.width + pass.setting.gap;
  if (!rect || unit <= 0) return 0;
  const column = Math.floor((rect.left - pass.origin + 1) / unit);
  const ceiling = pass.columns < 0 ? Number.MAX_SAFE_INTEGER : pass.columns - 1;
  return Math.max(0, Math.min(column, ceiling));
}

/**
 * The first character of one leaf.
 *
 * This mirrors `boundsFor` in components/Paginator.tsx, which is the file that
 * owns the search — it is not this round's to change, and it exports the
 * surface's handle rather than its search. The shape is the same, deliberately:
 * the
 * column a character sits in never decreases, and rises very nearly in step
 * with the character, so each leaf is looked for where the leaf before it says
 * it should be — one guess, then a bracket closed by interpolation with a
 * bisection every third step so that an unusual page cannot degrade it.
 */
function leafStart(pass: Pass, leaf: number): number {
  const target = leaf * pass.setting.leaves;
  const last = pass.total - 1;
  if (last <= 0 || pass.previous >= last) return Math.max(0, last);

  let a = pass.previous;
  let colA = target - pass.setting.leaves;
  let b = Math.min(last, pass.previous + pass.stride);
  let colB = columnOf(pass, b);
  let reach = pass.stride;
  while (colB < target && b < last) {
    a = b;
    colA = colB;
    reach *= 2;
    b = Math.min(last, b + reach);
    colB = columnOf(pass, b);
  }

  let steps = 0;
  while (b - a > 1) {
    let guess: number;
    if (++steps % BISECT_EVERY === 0 || colB <= colA) {
      guess = (a + b) >> 1;
    } else {
      // Aimed half a column short of the target: a column is a plateau, and
      // interpolating at the target itself closes the bracket one character at
      // a time.
      guess = a + Math.round(((target - 0.5 - colA) / (colB - colA)) * (b - a));
      if (guess <= a) guess = a + 1;
      if (guess >= b) guess = b - 1;
    }
    const column = columnOf(pass, guess);
    if (column >= target) {
      b = guess;
      colB = column;
    } else {
      a = guess;
      colA = column;
    }
  }
  return b;
}

function marksIn(marks: readonly Highlight[], chapter: number): Highlight[] {
  return marks.filter((m) => m.chapter === chapter).sort((a, b) => a.start - b.start);
}

/* ---- Reading a chapter without showing it -------------------------------- */

/** The chapter's visible text: its text nodes joined in document order, which
 * is the same string the surfaces build their offsets against. Parsed into an
 * inert document, so nothing in it loads or runs. */
export function textOf(html: string): string {
  if (!html || typeof document === "undefined") return "";
  try {
    const doc = document.implementation.createHTMLDocument("");
    doc.body.innerHTML = html;
    return doc.body.textContent ?? "";
  } catch {
    return "";
  }
}

/** Elements whose contents `text_of` does not count as the book's text. Mirrors
 * the list in core/src/sanitize.rs, as src/hooks/useNarration.ts mirrors it. */
const UNSPOKEN = new Set([
  "SCRIPT", "STYLE", "HEAD", "TITLE", "TEMPLATE", "NOSCRIPT", "SVG", "MATH", "CANVAS",
  "SELECT", "TEXTAREA", "BUTTON",
]);

/** The block elements whose edges count as whitespace. Same list, same source. */
const BLOCKS = new Set([
  "ADDRESS", "ARTICLE", "ASIDE", "BLOCKQUOTE", "BR", "CAPTION", "COL", "COLGROUP", "DD",
  "DETAILS", "DIV", "DL", "DT", "FIGCAPTION", "FIGURE", "FOOTER", "FORM", "H1", "H2", "H3",
  "H4", "H5", "H6", "HEADER", "HR", "LI", "MAIN", "NAV", "OL", "P", "PRE", "SECTION",
  "SUMMARY", "TABLE", "TBODY", "TD", "TFOOT", "TH", "THEAD", "TR",
]);

/** ASCII whitespace, which is what the collapse eats. U+00A0 is a character and
 * survives, so this is an explicit set rather than \s. */
const ASCII_SPACE = new Set([" ", "\t", "\n", "\r", "\f"]);

interface Walked {
  spoken: number[];
  page: number[];
  /** Characters emitted in the engine's coordinate so far. */
  out: number;
  /** A collapsed run of whitespace is owed a single space before the next
   * character, exactly as `text_of` owes it. */
  pending: boolean;
}

/** The translation for a chapter, or null where there is no chapter yet. */
export function offsetsOf(html: string): Offsets | null {
  if (!html || typeof document === "undefined") return null;
  try {
    const inert = document.implementation.createHTMLDocument("");
    inert.body.innerHTML = html;
    const walked: Walked = { spoken: [], page: [], out: 0, pending: false };
    walkOffsets(inert.body, walked);
    // One past the end of each, so an offset at the very end of a chapter — a
    // page anchor clamped there by a backward step — still translates.
    walked.spoken.push(walked.out);
    walked.page.push(walked.spoken.length - 1);
    return { spoken: walked.spoken, page: walked.page };
  } catch {
    return null;
  }
}

function walkOffsets(node: Node, walked: Walked): void {
  for (let child = node.firstChild; child; child = child.nextSibling) {
    if (child.nodeType === Node.TEXT_NODE) {
      const data = (child as Text).data;
      for (let i = 0; i < data.length; i++) {
        const character = data[i] ?? "";
        if (ASCII_SPACE.has(character)) {
          // Thrown away by the collapse: it stands at whatever the engine has
          // reached, so a position on it reads as the next spoken character.
          walked.spoken.push(walked.out);
          if (walked.out > 0) walked.pending = true;
          continue;
        }
        if (walked.pending && walked.out > 0) {
          // The one space the collapse puts back belongs to no character of the
          // markup; it is answered by the character that follows it.
          walked.page.push(walked.spoken.length);
          walked.out += 1;
        }
        walked.pending = false;
        walked.page.push(walked.spoken.length);
        walked.spoken.push(walked.out);
        walked.out += 1;
      }
      continue;
    }
    if (child.nodeType !== Node.ELEMENT_NODE) continue;
    const element = child as Element;
    const tag = element.tagName.toUpperCase();
    if (UNSPOKEN.has(tag)) {
      // Not the book's text to the engine, but still characters the surfaces
      // count, so the walk goes on and every one of them maps to this point.
      countSkipped(element, walked);
      walked.pending = true;
      continue;
    }
    if (BLOCKS.has(tag)) walked.pending = true;
    walkOffsets(element, walked);
    if (BLOCKS.has(tag)) walked.pending = true;
  }
}

/** Characters inside an element the engine does not read. They exist in the
 * surface's coordinate, so they take a place in the table; they all answer to
 * the engine position the element stands at. */
function countSkipped(node: Node, walked: Walked): void {
  for (let child = node.firstChild; child; child = child.nextSibling) {
    if (child.nodeType === Node.TEXT_NODE) {
      const length = (child as Text).data.length;
      for (let i = 0; i < length; i++) walked.spoken.push(walked.out);
      continue;
    }
    if (child.nodeType === Node.ELEMENT_NODE) countSkipped(child, walked);
  }
}
