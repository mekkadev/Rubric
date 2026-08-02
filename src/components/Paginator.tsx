/* Pagination by CSS multi-column, moved one leaf at a time.
 *
 * The chapter is laid out in columns exactly as wide as a page; the frame clips
 * all but the leaf in hand and the flow slides sideways to turn. Nothing
 * scrolls.
 *
 * A leaf is one page, or — above the threshold in THE SPREAD below — the two
 * pages of an open spread. Everything outside this file counts in leaves: a
 * turn moves a leaf, and on a spread that is both its pages at once.
 *
 * Every position is addressed as a character offset into the chapter's visible
 * text — the concatenation of its text nodes, in document order. Page numbers
 * are a property of the current layout and do not survive a change of window,
 * face or size; offsets do.
 *
 * THE SPREAD
 *
 * A book open on a desk is two pages, not one (DESIGN §5b). Two columns are set
 * side by side when — and only when — each of them can still hold the measure
 * the reader asked for, with a fold between them and a trim margin outside
 * each. The measure is never narrowed to make a second column fit: below that
 * width the page is single, and the reader loses nothing.
 *
 * The gutter is the column gap, so the two pages are one strip of paper with
 * nothing drawn between them but a hairline at the fold. The fold margin is two
 * baselines on each page; the trim margin is the Van de Graaf 1.618 of it and
 * takes whatever the window has over, so the type crowds the binding exactly as
 * it does in print. Each page carries its own folio at its own outer corner.
 *
 * WHAT MOVES, AND WHY IT IS SMALL
 *
 * A long chapter is a column strip tens of thousands of pixels wide. Animating
 * that strip means asking the compositor to hold — and on a turn, to re-raster
 * — a layer the width of the whole chapter, which is what made turning feel
 * slow. So the strip does not move. It sits inside a deck exactly three leaves
 * wide, painted and clipped to that size:
 *
 *     strip offset  F = −(leaf − 1) · step      set without a transition
 *     deck offset   D = −step                   the only animated value
 *
 * where the step is one leaf of travel: a column and its gap on a single page,
 * two of them on a spread. A forward turn puts the strip at its new offset and
 * the deck at 0 in the same frame — together a no-op on screen — then animates
 * the deck to −step. A backward turn does the same from −2·step. The deck
 * therefore never has to hold more than the leaf being left, the leaf being
 * entered, and the one after it, whatever the length of the chapter. Turning
 * the spread on doubles what the deck holds, because a leaf is now two pages;
 * it does not make what the deck holds depend on the chapter.
 *
 * NO LAYOUT READS DURING A TURN
 *
 * Geometry is measured once per reflow, in the ResizeObserver or after a
 * settings change, and cached. Placement arithmetic uses the cache. Page
 * boundaries are found by binary search over character offsets and memoised, so
 * a turn costs one search on first visit and nothing thereafter, and no frame
 * callback or transition handler reads the layout at all. */

import {
  forwardRef,
  useCallback,
  useEffect,
  useImperativeHandle,
  useLayoutEffect,
  useRef,
} from "react";
import { springEasing, TURN } from "../lib/spring";
import type { Highlight } from "../types";

const TURN_EASING = springEasing(TURN);
const FALLBACK_BASELINE = 15.5;
/** Leaves held by the moving element: the one being read, and one either side. */
const WINDOW = 3;
/** The margin at the fold, on each page of a spread, in baselines. */
const FOLD_BASELINES = 2;
/** The trim margin against the fold margin: the canon of DESIGN §5, which sets
 * the single page's inner margin at 1fr and its outer at 1.618fr. */
const TRIM_RATIO = 1.618;

export interface MarkBox {
  id: string;
  /** The leaf the mark falls on, counted the way a turn counts. */
  page: number;
  /** Distance from the top of the text area, snapped to the baseline grid. */
  top: number;
}

export interface Layout {
  /** Leaves the chapter runs to — what a turn steps through. */
  pages: number;
  /** Characters in the chapter's visible text. */
  length: number;
  marks: MarkBox[];
  /** Pages set on one leaf: two on a spread, one otherwise. */
  leaves?: number;
  /** Pages the chapter runs to, which is `pages` × `leaves` all but the last. */
  columns?: number;
}

/** A live selection, ready to become a mark. `x`/`y` are client coordinates. */
export interface Selected {
  start: number;
  end: number;
  text: string;
  x: number;
  y: number;
}

/** What a reading surface offers the page around it. Paginator and Scroller
 * both implement it, so the reader view can hold either without knowing
 * which. */
export interface SurfaceHandle {
  pageForOffset(offset: number): number;
  offsetForPage(page: number): number;
  textLength(): number;
  readSelection(): Selected | null;
}

export type PaginatorHandle = SurfaceHandle;

export interface SurfaceProps {
  html: string;
  lang: string | null;
  marks: Highlight[];
  page: number;
  /** Narrow window: marks carry a reference number in the text. */
  numbered: boolean;
  /** Changes whenever the typography changes, forcing a re-measure. */
  revision: string;
  onLayout: (layout: Layout) => void;
  /** The surface moved of its own accord and the page it shows has changed.
   * Pagination never moves on its own and never calls this; scrolling does,
   * every time the reader's own hand carries it to another screenful. */
  onPage?: (page: number) => void;
  /** `settings.spread`: whether two pages may be set at once where the window
   * is wide enough for both at the reader's measure. Left out, the document
   * element's `data-spread` is read instead, and failing that a spread is
   * allowed and the width alone decides. */
  spread?: boolean;
}

export interface TextMap {
  nodes: Text[];
  starts: number[];
  text: string;
}

interface Geometry {
  /** One column of travel: a page plus the gap after it. */
  unit: number;
  /** One leaf of travel: every column the leaf holds. */
  step: number;
  /** Pages set side by side: two on a spread, one otherwise. */
  leaves: number;
  baseline: number;
  /** Pages the chapter runs to. */
  columns: number;
  /** Leaves the chapter runs to. */
  pages: number;
  turnMs: number;
}

export const EMPTY_MAP: TextMap = { nodes: [], starts: [], text: "" };

export const Paginator = forwardRef<PaginatorHandle, SurfaceProps>(function Paginator(
  { html, lang, marks, page, numbered, revision, onLayout, spread },
  ref,
) {
  const frameRef = useRef<HTMLDivElement | null>(null);
  const deckRef = useRef<HTMLDivElement | null>(null);
  const flowRef = useRef<HTMLDivElement | null>(null);
  const gaugeRef = useRef<HTMLSpanElement | null>(null);
  const floorRef = useRef<HTMLSpanElement | null>(null);
  const foldRef = useRef<HTMLSpanElement | null>(null);
  const versoRef = useRef<HTMLSpanElement | null>(null);
  const rectoRef = useRef<HTMLSpanElement | null>(null);
  const foliosRef = useRef<HTMLDivElement | null>(null);
  const mapRef = useRef<TextMap>(EMPTY_MAP);
  const geomRef = useRef<Geometry>({
    unit: 1,
    step: 1,
    leaves: 1,
    baseline: FALLBACK_BASELINE,
    columns: 1,
    pages: 1,
    turnMs: 340,
  });
  /** First character of each leaf, filled in as leaves are visited. */
  const boundsRef = useRef<(number | undefined)[]>([]);
  const placedRef = useRef(page);
  /** The first character of the leaf in hand. A re-setting of the type — a new
   * measure, a new face, the spread turned on under the reader — finds the leaf
   * again from this, so the reader keeps their sentence rather than a number
   * the old layout gave that page. */
  const heldRef = useRef(0);
  /** Whether a spread is permitted at all; the width decides the rest. */
  const allowRef = useRef(true);
  const chapterRef = useRef<string | null>(null);
  // False from a re-measure until the next frame, so a reflow never animates.
  const settledRef = useRef(false);
  const timersRef = useRef({ frame: 0, release: 0 });
  const layoutRef = useRef(onLayout);
  layoutRef.current = onLayout;

  /** Which column a character sits in, measured against the strip itself. The
   * strip and the character move together — under the deck's transform and the
   * strip's own — so the difference between them is the position in the
   * chapter whatever either of them is doing at the time. One read of the
   * strip's box serves a whole search. */
  const columnAt = useCallback((offset: number, origin: number): number => {
    const map = mapRef.current;
    const total = map.text.length;
    if (total === 0) return 0;
    const rect = rectFor(map, Math.max(0, Math.min(offset, total - 1)));
    const { unit, columns } = geomRef.current;
    if (!rect || unit <= 0) return 0;
    return Math.max(0, Math.min(Math.floor((rect.left - origin + 1) / unit), columns - 1));
  }, []);

  const pageOf = useCallback(
    (offset: number): number => {
      const flow = flowRef.current;
      if (!flow) return 0;
      const { leaves, pages } = geomRef.current;
      const column = columnAt(offset, flow.getBoundingClientRect().left);
      return Math.max(0, Math.min(Math.floor(column / leaves), pages - 1));
    },
    [columnAt],
  );

  /** The folio of each page of the leaf in hand. A page number is written, not
   * rendered: a turn must not wait on React, and these two numbers sit outside
   * the deck's containment where a text change costs nothing the turn can see.
   * The recto is left blank where the chapter ends on the verso — a book leaves
   * that page blank too. */
  const writeFolios = useCallback((leaf: number) => {
    const verso = versoRef.current;
    const recto = rectoRef.current;
    if (!verso || !recto) return;
    const { leaves, columns } = geomRef.current;
    if (leaves < 2) {
      verso.textContent = "";
      recto.textContent = "";
      return;
    }
    const first = leaf * leaves + 1;
    verso.textContent = String(first);
    recto.textContent = first + 1 <= columns ? String(first + 1) : "";
  }, []);

  /* Both offsets are set in one frame; only the deck's is allowed to animate. */
  const place = useCallback(
    (target: number, from: number | null) => {
      const deck = deckRef.current;
      const flow = flowRef.current;
      if (!deck || !flow) return;
      const timers = timersRef.current;
      cancelAnimationFrame(timers.frame);
      window.clearTimeout(timers.release);

      const { step, turnMs } = geomRef.current;
      const previous = from ?? target;
      const animate = from !== null && Math.abs(target - previous) === 1;

      flow.style.transform = `translateX(${strip(target, step)}px)`;
      deck.style.transition = "none";
      const start = animate ? (target > previous ? 0 : -2 * step) : -step;
      deck.style.transform = `translate3d(${start}px, 0, 0)`;
      writeFolios(target);
      if (!animate) {
        deck.style.willChange = "auto";
        return;
      }

      // Promoted only for the length of the turn. A layer held permanently costs
      // memory on every chapter the reader is not turning.
      deck.style.willChange = "transform";
      trace?.begin();
      timers.frame = requestAnimationFrame(() => {
        deck.style.transition = `transform var(--turn-duration) ${TURN_EASING}`;
        deck.style.transform = `translate3d(${-step}px, 0, 0)`;
        timers.release = window.setTimeout(() => {
          deck.style.willChange = "auto";
        }, turnMs + 60);
      });
    },
    [writeFolios],
  );

  const measure = useCallback(() => {
    const frame = frameRef.current;
    const deck = deckRef.current;
    const flow = flowRef.current;
    if (!frame || !deck || !flow) return;

    const baseline = readBaseline(frame);
    const leading = baseline * 2;
    const frameBox = frame.getBoundingClientRect();

    /* The measure the reader asked for, resolved against the face actually in
     * use. The gauge is set to `var(--measure)` and to nothing else, so its
     * width is the column a page owes the reader whatever the window is doing
     * — which the frame's own width cannot say, since on a single page the
     * frame is the measure and would answer that a spread never fits. */
    const gauged = gaugeRef.current?.getBoundingClientRect().width ?? 0;
    const asked = gauged > 0 ? gauged : frameBox.width;
    const gaugedFloor = floorRef.current?.getBoundingClientRect().width ?? 0;
    const floor = gaugedFloor > 0 ? Math.min(gaugedFloor, asked) : asked;

    /* Two pages wherever each can still be set at a measure a book would own.
     *
     * The threshold was the asked measure exactly, and on a laptop that meant
     * the spread never appeared: two pages at sixty-six characters need more
     * paper than a 14-inch screen has once the contents are standing. A printed
     * octavo runs to about fifty-five characters a page, so a spread set a
     * little under what was asked is a book and not a squeeze — and refusing
     * the second page outright was the worse answer. Below the floor there is
     * no spread; the measure is never taken past it. */
    const inner = baseline * FOLD_BASELINES;
    const fold = inner * 2;
    const trim = inner * TRIM_RATIO;
    const room = roomFor(frame, frameBox.width);
    const margins = fold + trim * 2;
    const each = (room - margins) / 2;
    const two = allowRef.current && each >= floor;
    const leaves = two ? 2 : 1;

    const width = Math.max(1, Math.floor(two ? Math.min(asked, each) : frameBox.width));
    // The gutter is the column gap: the pages are one strip of paper, and the
    // only thing between them is the hairline at the fold.
    const gap = Math.round(two ? fold : leading);
    const unit = width + gap;
    const step = unit * leaves;
    // A spread carries a folio on each of its pages, so the type stops one line
    // short of the foot and the numbers stand in the space it leaves.
    const band = two ? leading : 0;
    // Snap the column to whole lines so text sits on the baseline grid and no
    // line is cut in half by the bottom of the frame.
    const height = Math.max(leading, Math.floor((frameBox.height - band) / leading) * leading);

    flow.style.width = `${width}px`;
    flow.style.height = `${height}px`;
    flow.style.columnWidth = `${width}px`;
    flow.style.columnGap = `${gap}px`;
    deck.style.width = `${step * WINDOW - gap}px`;
    deck.style.height = `${height}px`;

    frame.dataset.spread = two ? "true" : "false";
    publishLeaf(frame, two ? width * leaves + gap : null);
    if (foldRef.current) foldRef.current.style.height = two ? `${height}px` : "0px";
    if (foliosRef.current) foliosRef.current.style.top = `${height}px`;

    geomRef.current = {
      unit,
      step,
      leaves,
      baseline,
      columns: 1,
      pages: 1,
      turnMs: readMs(frame, "--turn-duration", 340),
    };

    settledRef.current = false;
    place(placedRef.current, null);

    const stripBox = flow.getBoundingClientRect();
    const total = mapRef.current.text.length;
    let columns = Math.max(1, Math.round((flow.scrollWidth + gap) / unit));
    // scrollWidth is unreliable across engines for overflow columns; the last
    // character's own position is not.
    if (total > 0) {
      geomRef.current.columns = Number.MAX_SAFE_INTEGER;
      columns = Math.max(columns, columnAt(total - 1, stripBox.left) + 1);
    }
    geomRef.current.columns = columns;
    const pages = Math.max(1, Math.ceil(columns / leaves));
    geomRef.current.pages = pages;
    boundsRef.current = [];

    const boxes = markBoxes(flow, stripBox, geomRef.current);

    // The reader keeps their sentence across a re-setting of the type, and that
    // includes the spread being turned on or off under them.
    const held =
      total > 0
        ? Math.min(Math.floor(columnAt(heldRef.current, stripBox.left) / leaves), pages - 1)
        : 0;
    placedRef.current = held;
    place(held, null);

    requestAnimationFrame(() => {
      settledRef.current = true;
    });

    layoutRef.current({ pages, length: total, marks: boxes, leaves, columns });
  }, [columnAt, place]);

  const offsetOfPage = useCallback(
    (target: number): number => {
      const flow = flowRef.current;
      const total = mapRef.current.text.length;
      const { pages, leaves } = geomRef.current;
      const wanted = Math.max(0, Math.min(target, pages - 1));
      const hold = (at: number) => {
        if (wanted === placedRef.current) heldRef.current = at;
        return at;
      };
      if (!flow || total === 0 || wanted === 0) return hold(0);

      const bounds = boundsRef.current;
      const known = bounds[wanted];
      if (known !== undefined) return hold(known);

      // Leaves are visited in order, so the leaf before this one has almost
      // always been resolved already and the search starts next to its answer.
      let lo = 0;
      for (let p = wanted - 1; p > 0; p--) {
        const seen = bounds[p];
        if (seen !== undefined) {
          lo = seen;
          break;
        }
      }
      const first = wanted * leaves;
      const origin = flow.getBoundingClientRect().left;
      let hi = total - 1;
      let best = total - 1;
      while (lo <= hi) {
        const mid = (lo + hi) >> 1;
        if (columnAt(mid, origin) >= first) {
          best = mid;
          hi = mid - 1;
        } else {
          lo = mid + 1;
        }
      }
      bounds[wanted] = best;
      return hold(best);
    },
    [columnAt],
  );

  useImperativeHandle(
    ref,
    (): SurfaceHandle => ({
      pageForOffset: (offset) => pageOf(offset),
      offsetForPage: (target) => offsetOfPage(target),
      textLength: () => mapRef.current.text.length,
      readSelection: () => readSelectionIn(flowRef.current, mapRef.current),
    }),
    [pageOf, offsetOfPage],
  );

  useLayoutEffect(() => {
    const flow = flowRef.current;
    if (!flow) return;
    flow.innerHTML = html;
    applyMarks(flow, marks, numbered);
    mapRef.current = buildMap(flow);
    // A new chapter opens at its beginning; a mark added to the one in hand
    // must not move the reader off the sentence they made it on.
    if (chapterRef.current !== html) {
      chapterRef.current = html;
      heldRef.current = 0;
    }
    measure();
  }, [html, marks, numbered, measure]);

  useLayoutEffect(() => {
    measure();
  }, [revision, measure]);

  /* settings.spread, however it reaches this surface. Toggled while reading it
   * is only another reflow, and a reflow already keeps the reader's place. */
  useLayoutEffect(() => {
    allowRef.current = allowed(spread);
    measure();
  }, [spread, measure]);

  useEffect(() => {
    if (typeof MutationObserver === "undefined") return;
    const observer = new MutationObserver(() => {
      const next = allowed(spread);
      if (next === allowRef.current) return;
      allowRef.current = next;
      measure();
    });
    observer.observe(document.documentElement, {
      attributes: true,
      attributeFilter: ["data-spread"],
    });
    return () => observer.disconnect();
  }, [spread, measure]);

  /* The frame and the page it sits on are both watched. The frame alone is not
   * enough: on a spread it is held to the width of the spread, so a window that
   * narrows past the threshold changes the page around it without changing the
   * frame at all. */
  useEffect(() => {
    const frame = frameRef.current;
    if (!frame || typeof ResizeObserver === "undefined") return;
    const observer = new ResizeObserver(() => measure());
    observer.observe(frame);
    const region = frame.closest(".reader");
    if (region instanceof HTMLElement && region !== frame) observer.observe(region);
    return () => observer.disconnect();
  }, [measure]);

  // A reading face that arrives after first paint changes every line break.
  useEffect(() => {
    let live = true;
    void document.fonts?.ready.then(() => {
      if (live) measure();
    });
    return () => {
      live = false;
    };
  }, [measure]);

  useLayoutEffect(() => {
    const from = settledRef.current ? placedRef.current : null;
    placedRef.current = page;
    place(page, from);
  }, [page, place]);

  useEffect(() => {
    const timers = timersRef.current;
    const region = frameRef.current?.closest(".reader");
    return () => {
      cancelAnimationFrame(timers.frame);
      window.clearTimeout(timers.release);
      if (region instanceof HTMLElement) region.style.removeProperty("--leaf-width");
    };
  }, []);

  return (
    <div className="reader__frame" ref={frameRef} data-spread="false">
      {/* The measure the reader asked for, held as a live length. It draws
        * nothing; it exists so the threshold is decided against the column a
        * page owes them rather than against the window. */}
      <span className="reader__gauge" ref={gaugeRef} aria-hidden="true" />
      <span className="reader__floor" ref={floorRef} aria-hidden="true" />
      <div className="reader__deck" ref={deckRef}>
        <div className="reader__flow" ref={flowRef} lang={lang ?? undefined} />
      </div>
      <span className="reader__fold" ref={foldRef} aria-hidden="true" />
      <div className="reader__folios" ref={foliosRef}>
        <span className="reader__folio tnum" ref={versoRef} />
        <span className="reader__folio tnum" ref={rectoRef} />
      </div>
    </div>
  );
});

/** Where the strip sits so that `leaf` fills the deck's second slot. */
function strip(leaf: number, step: number): number {
  return -(leaf - 1) * step;
}

/** Whether a spread is permitted. The page around the surface says so; failing
 * that the document element does; failing that, the width alone decides. */
function allowed(given: boolean | undefined): boolean {
  if (given !== undefined) return given;
  if (typeof document === "undefined") return true;
  return document.documentElement.dataset.spread !== "false";
}

/** How much paper the reading page has across it, however it is set. Read from
 * the page rather than from the frame: on a single page the frame is exactly
 * the measure, and asking it would answer that a spread never fits. */
function roomFor(frame: HTMLElement, fallback: number): number {
  const region = frame.closest(".reader");
  if (!(region instanceof HTMLElement)) return fallback;
  const style = getComputedStyle(region);
  const pad = parseFloat(style.paddingLeft) + parseFloat(style.paddingRight);
  const room = region.clientWidth - (Number.isFinite(pad) ? pad : 0);
  return room > 0 ? room : fallback;
}

/** The width of the open spread, published to the page around it so the running
 * head and the strip at the foot end where the trim margins begin. Written only
 * when it differs from what is already there — a write that changes nothing
 * cannot start a resize loop — and the comparison is against the page itself
 * rather than a remembered value, which a remount would leave stale. Reading an
 * inline style costs no layout. */
function publishLeaf(frame: HTMLElement, value: number | null): void {
  const region = frame.closest(".reader");
  if (!(region instanceof HTMLElement)) return;
  const next = value === null ? "" : `${value}px`;
  if (next === region.style.getPropertyValue("--leaf-width")) return;
  if (next) region.style.setProperty("--leaf-width", next);
  else region.style.removeProperty("--leaf-width");
}

export function readBaseline(el: Element): number {
  const raw = getComputedStyle(el).getPropertyValue("--baseline");
  const value = parseFloat(raw);
  return Number.isFinite(value) && value > 0 ? value : FALLBACK_BASELINE;
}

function readMs(el: Element, name: string, fallback: number): number {
  const raw = getComputedStyle(el).getPropertyValue(name).trim();
  const value = parseFloat(raw);
  if (!Number.isFinite(value)) return fallback;
  return raw.endsWith("ms") ? value : value * 1000;
}

export function buildMap(root: HTMLElement): TextMap {
  const walker = document.createTreeWalker(root, NodeFilter.SHOW_TEXT, {
    acceptNode: (node) =>
      node.parentElement?.dataset.ref === undefined && node.nodeValue
        ? NodeFilter.FILTER_ACCEPT
        : NodeFilter.FILTER_REJECT,
  });
  const nodes: Text[] = [];
  const starts: number[] = [];
  const parts: string[] = [];
  let total = 0;
  for (let node = walker.nextNode(); node; node = walker.nextNode()) {
    const text = node as Text;
    nodes.push(text);
    starts.push(total);
    parts.push(text.data);
    total += text.data.length;
  }
  return { nodes, starts, text: parts.join("") };
}

function locate(map: TextMap, offset: number): { node: Text; at: number } | null {
  if (map.nodes.length === 0) return null;
  const target = Math.max(0, Math.min(offset, map.text.length));
  let lo = 0;
  let hi = map.nodes.length - 1;
  while (lo < hi) {
    const mid = (lo + hi + 1) >> 1;
    if ((map.starts[mid] ?? 0) <= target) lo = mid;
    else hi = mid - 1;
  }
  const node = map.nodes[lo];
  const start = map.starts[lo];
  if (!node || start === undefined) return null;
  return { node, at: Math.max(0, Math.min(target - start, node.data.length)) };
}

/** Box of the character at `offset`, skipping forward past collapsed space. */
export function rectFor(map: TextMap, offset: number): DOMRect | null {
  const range = document.createRange();
  for (let probe = offset, tries = 0; tries < 6; tries++, probe++) {
    const spot = locate(map, probe);
    if (!spot) return null;
    if (spot.at >= spot.node.data.length) continue;
    range.setStart(spot.node, spot.at);
    range.setEnd(spot.node, spot.at + 1);
    const rect = range.getBoundingClientRect();
    if (rect.width > 0 || rect.height > 0) return rect;
  }
  return null;
}

/** Offset of a DOM position, for positions the browser hands us in a Selection. */
function offsetOf(map: TextMap, node: Node, within: number): number | null {
  if (node.nodeType === Node.TEXT_NODE) {
    const index = map.nodes.indexOf(node as Text);
    if (index < 0) return null;
    return (map.starts[index] ?? 0) + within;
  }
  const child = node.childNodes[within] ?? node.lastChild;
  if (!child) return null;
  const walker = document.createTreeWalker(child, NodeFilter.SHOW_TEXT);
  const first = (walker.nextNode() ?? child) as Node;
  if (first.nodeType !== Node.TEXT_NODE) return null;
  const index = map.nodes.indexOf(first as Text);
  return index < 0 ? null : (map.starts[index] ?? 0);
}

export function readSelectionIn(flow: HTMLElement | null, map: TextMap): Selected | null {
  if (!flow) return null;
  const selection = window.getSelection();
  if (!selection || selection.isCollapsed || selection.rangeCount === 0) return null;
  const range = selection.getRangeAt(0);
  if (!flow.contains(range.commonAncestorContainer)) return null;

  const from = offsetOf(map, range.startContainer, range.startOffset);
  const to = offsetOf(map, range.endContainer, range.endOffset);
  if (from === null || to === null) return null;
  const start = Math.min(from, to);
  const end = Math.max(from, to);
  const text = map.text.slice(start, end).replace(/\s+/g, " ").trim();
  if (!text) return null;

  const rects = range.getClientRects();
  const last = rects.length > 0 ? rects[rects.length - 1] : range.getBoundingClientRect();
  if (!last) return null;
  return { start, end, text, x: last.left, y: last.bottom };
}

/** Wrap each highlight's spans in `<mark>`, in the order the reader made them. */
export function applyMarks(root: HTMLElement, marks: Highlight[], numbered: boolean): void {
  marks.forEach((mark, index) => {
    const map = buildMap(root);
    const segments: HTMLElement[] = [];
    for (let i = 0; i < map.nodes.length; i++) {
      const node = map.nodes[i];
      const nodeStart = map.starts[i];
      if (!node || nodeStart === undefined) continue;
      const from = Math.max(mark.start, nodeStart) - nodeStart;
      const to = Math.min(mark.end, nodeStart + node.data.length) - nodeStart;
      if (to <= from) continue;
      let piece = node;
      if (to < piece.data.length) piece.splitText(to);
      if (from > 0) piece = piece.splitText(from);
      const element = document.createElement("mark");
      element.className = "mark";
      element.dataset.mark = mark.id;
      piece.parentNode?.replaceChild(element, piece);
      element.appendChild(piece);
      segments.push(element);
    }
    const last = segments[segments.length - 1];
    if (numbered && last) {
      const reference = document.createElement("sup");
      reference.className = "ref";
      reference.dataset.ref = mark.id;
      reference.textContent = String(index + 1);
      last.after(reference);
    }
  });
}

function markBoxes(flow: HTMLElement, origin: DOMRect, geom: Geometry): MarkBox[] {
  const { unit, leaves, baseline, columns } = geom;
  const seen = new Set<string>();
  const boxes: MarkBox[] = [];
  flow.querySelectorAll<HTMLElement>("mark[data-mark]").forEach((element) => {
    const id = element.dataset.mark;
    if (!id || seen.has(id)) return;
    seen.add(id);
    const rect = element.getBoundingClientRect();
    const column =
      unit > 0
        ? Math.max(0, Math.min(Math.floor((rect.left - origin.left + 1) / unit), columns - 1))
        : 0;
    boxes.push({
      id,
      page: Math.floor(column / leaves),
      top: Math.round((rect.top - origin.top) / baseline) * baseline,
    });
  });
  return boxes;
}

/* ---- Frame timing, in development only ---------------------------------- */

/** What the last turn cost, in milliseconds between presented frames. */
export interface TurnFrames {
  /** Interval between consecutive animation frames, in order. */
  durations: number[];
  /** Any frame the engine itself reported as long, over the same window. */
  longFrames: number[];
  /** The display's own interval, as observed: 8.3 on ProMotion, 16.7 on 60 Hz. */
  median: number;
  /** Longest interval, and how many ran half again past the display's. */
  worst: number;
  dropped: number;
}

declare global {
  interface Window {
    /** Development build only. Frame intervals across the last page turn. */
    __rubricFrames?: () => TurnFrames;
  }
}

/** A turn is 340ms; watch a little past it to catch the settle. */
const WATCH = 520;

const trace = createTrace();

function createTrace(): { begin: () => void } | null {
  if (!import.meta.env.DEV || typeof window === "undefined") return null;

  const long: { start: number; duration: number }[] = [];
  try {
    const observer = new PerformanceObserver((list) => {
      for (const entry of list.getEntries()) {
        long.push({ start: entry.startTime, duration: entry.duration });
      }
      if (long.length > 120) long.splice(0, long.length - 120);
    });
    observer.observe({ type: "long-animation-frame", buffered: true });
  } catch {
    // An engine without long-animation-frame still reports frame intervals.
  }

  let last: TurnFrames = { durations: [], longFrames: [], median: 0, worst: 0, dropped: 0 };
  let running = false;
  window.__rubricFrames = () => last;

  return {
    begin() {
      if (running) return;
      running = true;
      const durations: number[] = [];
      // The first callback only fixes the starting point: a frame timestamp
      // can predate the call that asked for it.
      let from = 0;
      let previous = 0;
      const step = (now: number) => {
        if (previous === 0) {
          from = now;
          previous = now;
          requestAnimationFrame(step);
          return;
        }
        durations.push(Math.round((now - previous) * 100) / 100);
        previous = now;
        if (now - from < WATCH) {
          requestAnimationFrame(step);
          return;
        }
        running = false;
        const sorted = [...durations].sort((a, b) => a - b);
        const median = sorted[sorted.length >> 1] ?? 0;
        last = {
          durations,
          longFrames: long
            .filter((entry) => entry.start >= from && entry.start <= now)
            .map((entry) => Math.round(entry.duration * 100) / 100),
          median,
          worst: durations.reduce((most, d) => Math.max(most, d), 0),
          dropped: median > 0 ? durations.filter((d) => d > median * 1.5).length : 0,
        };
      };
      requestAnimationFrame(step);
    },
  };
}
