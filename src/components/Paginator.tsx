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
 * A book open on a desk is two pages, not one. Two columns are set side by side
 * when — and only when — each of them can still hold the measure the reader
 * asked for, with a fold between them and a trim margin outside each. The
 * measure is never narrowed to make a second column fit: below that width the
 * page is single, and the reader loses nothing.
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
 *     strip offset  F = −(anchor − 1) · step    set when the deck is repainted
 *     deck offset   D = base + offset           the only animated value
 *
 * where the step is one leaf of travel — a column and its gap on a single page,
 * two of them on a spread — `offset` is the gesture's own coordinate, zero when
 * the page is at rest, and `base` is where the deck sits with the leaf on the
 * glass square in the frame. The deck therefore never has to hold more than the
 * leaf being left, the leaf being entered, and the one after it, whatever the
 * length of the chapter.
 *
 * AND WHY THE STRIP WAITS
 *
 * Moving the strip is the one genuinely expensive thing this file does: the
 * deck's contents change under it and three leaves of type have to be painted
 * again, at whatever the display rasterises at. So it is never done while the
 * page is moving. A turn commits into a leaf the deck is already holding — the
 * slot the page has just been carried over — and only the deck's own origin
 * moves, which costs a transform and nothing else. The strip catches up when
 * the page has come to rest, or at the start of the next gesture if a hand
 * arrives before the spring has finished. `anchor` is the leaf the strip is set
 * for and `placed` the leaf on the glass; between the commit and the rest they
 * differ by one, and `base` carries exactly that difference so that the two
 * writes are, on screen, no write at all.
 *
 * THE TURN IS A GESTURE, NOT AN ANIMATION
 *
 * Every turn — a flick across the trackpad, a finger on the glass, an arrow
 * key, a jump from the palette — goes through the one engine in
 * hooks/useTurnGesture.ts. While a hand is on the page the page is the hand's;
 * when it lets go the spring in lib/physics.ts carries the speed it was given
 * and either finishes the turn or brings it back. There is no second path and
 * no cancelled animation, which is why a flick that arrives mid-turn takes the
 * page over where it is rather than snapping it somewhere.
 *
 * The engine hands this file one number a frame and this file writes one
 * transform with it. It writes nothing else on a frame: `will-change` goes on
 * from the event that begins a gesture and comes off from the engine's `onRest`
 * — never from the frame callback, where a write that is not a transform would
 * cost a style pass the turn cannot afford.
 *
 * The leaf changes at the moment the turn commits, not when the animation ends:
 * the folio is written and the engine shifts its own coordinate by a step in
 * the same task, so nothing on screen moves at the changeover and the reader's
 * next gesture is already about the new page. The page around this one is told
 * through `onPage` at that same moment.
 *
 * NO LAYOUT READS DURING A TURN
 *
 * Geometry is measured once per reflow, in the ResizeObserver or after a
 * settings change, and cached. Placement arithmetic uses the cache. So does
 * every question this surface answers: the first character of every leaf is
 * resolved in `boundsFor` at the end of a measurement, in the same batch that
 * is already reading the layout, and `offsetForPage` and `pageForOffset` are
 * afterwards lookups in that table. They used to be a binary search over range
 * boxes, which put about fifteen forced layouts of the whole column strip on
 * the frame path of every single turn. No frame callback, no gesture handler
 * and no turn reads the layout at all.
 *
 * A measurement is expensive enough that it is also worth not repeating: a
 * resize that leaves the column geometry exactly as it was cannot have changed
 * a line break, and everything that could change one without changing the
 * geometry bumps the revision `measure` stamps its findings with. */

import {
  forwardRef,
  useCallback,
  useEffect,
  useImperativeHandle,
  useLayoutEffect,
  useRef,
} from "react";
import {
  useTurnGesture,
  type TurnDirection,
  type TurnGesture,
  type TurnGestureOptions,
  type TurnPhase,
} from "../hooks/useTurnGesture";
import { springFor } from "../lib/physics";
import type { Highlight } from "../types";

const FALLBACK_BASELINE = 15.5;
/** Leaves held by the moving element: the one being read, and one either side. */
const WINDOW = 3;
/** The margin at the fold, on each page of a spread, in baselines. */
const FOLD_BASELINES = 2;
/** The trim margin against the fold margin: the canon of DESIGN §5, which sets
 * the single page's inner margin at 1fr and its outer at 1.618fr. */
const TRIM_RATIO = 1.618;
/** The turn's damping ratio: a touch under one, so the arriving page settles
 * rather than stops. The duration it is sized against is `--turn-duration`. */
const TURN_DAMPING = 0.82;
/** A pause this long ends one two-finger gesture — the same figure the engine
 * reads a trackpad's ending with, because it is the same ending. It is here so
 * that a gesture handed to the page around this surface, because the chapter
 * ran out under it, is handed over whole. */
const GESTURE_END = 140;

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
   * Scrolling calls this every time the reader's own hand carries it to another
   * screenful; pagination calls it the moment a gesture commits a turn, which
   * is before the page has finished arriving — the turn is the gesture's, and
   * React is told about it rather than asked to run it. */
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
  { html, lang, marks, page, numbered, revision, onLayout, onPage, spread },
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
  /** First character of each leaf. Resolved whole, once per re-setting of the
   * type, so that nothing has to be measured to answer a turn. */
  const boundsRef = useRef<number[]>([0]);
  const placedRef = useRef(page);
  /** The leaf the strip is set for, which is the leaf in the deck's middle
   * slot. Equal to `placedRef` at rest; one behind it while a turn that has
   * committed is still arriving, because the strip waits for the quiet. */
  const anchoredRef = useRef(page);
  /** The first character of the leaf in hand. A re-setting of the type — a new
   * measure, a new face, the spread turned on under the reader — finds the leaf
   * again from this, so the reader keeps their sentence rather than a number
   * the old layout gave that page. */
  const heldRef = useRef(0);
  /** Whether a spread is permitted at all; the width decides the rest. */
  const allowRef = useRef(true);
  const chapterRef = useRef<string | null>(null);
  /** Bumped by everything that can change a line break without changing the
   * frame: a chapter, a mark, a face, a size, the spread, a font arriving. */
  const revisedRef = useRef(0);
  /** That revision and the column geometry it was measured at. */
  const stampRef = useRef("");
  /** What the last full measurement found, kept so that a resize which changed
   * no geometry does not have to find it again. */
  const foundRef = useRef<{ columns: number; pages: number; marks: MarkBox[] } | null>(null);
  // False from a re-measure until the next frame, so a reflow never animates.
  const settledRef = useRef(false);
  const settleRef = useRef(0);
  const layoutRef = useRef(onLayout);
  layoutRef.current = onLayout;
  const pagedRef = useRef(onPage);
  pagedRef.current = onPage;

  /** Where the deck sits with the leaf on the glass square in the frame. −step
   * whenever the strip is anchored under it, one step further out while a
   * committed turn is still arriving. The gesture's offset is added to it and
   * nothing else ever is. */
  const baseRef = useRef(0);
  /** Whether the deck is promoted at the moment. */
  const hintedRef = useRef(false);
  /** Set while a turn that the `page` prop has already been told about is being
   * run, so the page around this one is not told about it twice. */
  const silentRef = useRef(false);
  /** Set for the rest of a gesture that ran off the end of the chapter, which
   * makes it the reading page's gesture and not this one's: the page steps the
   * chapter, and this surface must not also take a leaf out of the new one. */
  const givenRef = useRef(false);
  const gestureRef = useRef<TurnGesture | null>(null);
  /* One options object for the life of the surface, so that a re-render cannot
   * hand the engine a new closure and a measurement can put the new step and
   * the new springs straight into it — the engine reads it at the moment of the
   * event, and a measurement does not re-render this component. */
  const optionsRef = useRef<TurnGestureOptions | null>(null);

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

  /** The compositor hint, on for the length of a gesture and off again after
   * it. A layer held permanently costs memory on every chapter nobody is
   * turning, and this is the only property other than the transform that this
   * file ever writes — never from a frame callback. */
  const hint = useCallback((on: boolean) => {
    const deck = deckRef.current;
    if (!deck || hintedRef.current === on) return;
    hintedRef.current = on;
    deck.style.willChange = on ? "transform" : "auto";
  }, []);

  /** The one thing a frame is allowed to do. One transform, no reads, no other
   * property, no React. */
  const write = useCallback((offset: number, _phase: TurnPhase) => {
    const deck = deckRef.current;
    if (!deck) return;
    deck.style.transform = `translate3d(${baseRef.current + offset}px, 0, 0)`;
  }, []);

  /** Put the strip back under the leaf on the glass, so that leaf is in the
   * deck's middle slot again and there is a painted leaf either side of it.
   *
   * Nothing on screen moves: the deck's own origin is moved back by exactly
   * what the strip moved forward, in the same task. What does happen is a
   * repaint — the deck's contents have changed under it, three leaves of type
   * at whatever the display rasterises at — and that is the single most
   * expensive thing this file does. So it is never done while the page is
   * moving. It is done when the page has come to rest, and at the start of a
   * gesture if a previous turn has not rested yet. */
  const reanchor = useCallback(() => {
    const leaf = placedRef.current;
    if (anchoredRef.current === leaf) return;
    const flow = flowRef.current;
    const deck = deckRef.current;
    const { step } = geomRef.current;
    anchoredRef.current = leaf;
    baseRef.current = -step;
    if (flow) flow.style.transform = `translate3d(${strip(leaf, step)}px, 0, 0)`;
    if (deck) {
      const offset = gestureRef.current?.offset() ?? 0;
      deck.style.transform = `translate3d(${baseRef.current + offset}px, 0, 0)`;
    }
  }, []);

  /** The turn has committed.
   *
   * The leaf being entered is already in the deck — it is the slot the page has
   * just been carried over — so the strip does not move and nothing repaints.
   * The deck's origin takes the step instead, and the engine shifts its own
   * coordinate by the same step in the same task, so the glass does not change.
   * The strip catches up at `onRest`, when it is free.
   *
   * The page around this one is told now rather than when the spring has
   * finished, because by now the turn has happened: the reader's next gesture
   * is already about the new page. */
  const onTurn = useCallback(
    (direction: TurnDirection) => {
      const next = placedRef.current + direction;
      placedRef.current = next;
      heldRef.current = boundsRef.current[next] ?? heldRef.current;
      writeFolios(next);
      hint(true);
      const slot = next - anchoredRef.current;
      if (slot >= -1 && slot <= 1) baseRef.current -= direction * geomRef.current.step;
      else reanchor();
      trace?.begin();
      if (!silentRef.current) pagedRef.current?.(next);
    },
    [hint, reanchor, writeFolios],
  );

  /* The page has arrived and the main thread has nothing to do. This is where
   * the repaint the turn did not pay for is paid for, and where the compositor
   * hint goes — the two things the engine's documentation says belong here. */
  const onRest = useCallback(() => {
    reanchor();
    hint(false);
  }, [hint, reanchor]);

  /** Whether there is another leaf that way in this chapter, and whether this
   * gesture is still this surface's to answer. There may be another chapter,
   * and the page around this one is the only thing that can step to it; see the
   * wheel guard below. */
  const canTurn = useCallback((direction: TurnDirection) => {
    if (givenRef.current) return false;
    const next = placedRef.current + direction;
    return next >= 0 && next < geomRef.current.pages;
  }, []);

  /** Put the leaf on the glass with no motion at all: a reflow, a chapter, a
   * jump across the book. */
  const place = useCallback(
    (target: number) => {
      const flow = flowRef.current;
      const deck = deckRef.current;
      const { step } = geomRef.current;
      placedRef.current = target;
      anchoredRef.current = target;
      baseRef.current = -step;
      if (flow) flow.style.transform = `translate3d(${strip(target, step)}px, 0, 0)`;
      if (deck) deck.style.transform = `translate3d(${-step}px, 0, 0)`;
      writeFolios(target);
      hint(false);
    },
    [hint, writeFolios],
  );

  /** Which column a character sits in, measured against the strip itself. The
   * strip and the character move together — under the deck's transform and the
   * strip's own — so the difference between them is the position in the
   * chapter whatever either of them is doing at the time. One read of the
   * strip's box serves a whole search, and every search this file makes happens
   * inside a measurement. */
  const columnAt = useCallback((offset: number, origin: number): number => {
    const map = mapRef.current;
    const total = map.text.length;
    if (total === 0) return 0;
    const rect = rectFor(map, Math.max(0, Math.min(offset, total - 1)));
    const { unit, columns } = geomRef.current;
    if (!rect || unit <= 0) return 0;
    return Math.max(0, Math.min(Math.floor((rect.left - origin + 1) / unit), columns - 1));
  }, []);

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

    const turnMs = readMs(frame, "--turn-duration", 340);
    geomRef.current = {
      unit,
      step,
      leaves,
      baseline,
      columns: 1,
      pages: 1,
      turnMs,
    };

    /* What the gesture engine has to be told, and the only things it is ever
     * told: how far one leaf is, and the two springs, both sized from the token
     * that names the turn's duration. The engine never measures anything. */
    const options = optionsRef.current;
    if (options) {
      options.width = step;
      options.spring = springFor(turnMs, TURN_DAMPING);
      options.edgeSpring = springFor(turnMs, 1);
    }

    /* A resize that did not change the column geometry cannot have changed a
     * line break, so the boundaries and the marks are still the ones already
     * measured and none of the work below is worth doing again. Everything that
     * could change a line break without changing the geometry bumps the
     * revision in the stamp, so this is a comparison and not a guess.
     *
     * It matters because a ResizeObserver on the reading page fires for things
     * that are not resizes of anything this file cares about — a selection
     * offered, a note opened, a voice line appearing — and a full measurement
     * is the most expensive thing here.
     *
     * It is settled here, before the page is placed, because placing it writes
     * the folios and a folio is a question about the column count: the recto of
     * a spread is blank exactly where the chapter has no page to put there. Ask
     * it against the `columns: 1` the geometry was just reset to and the last
     * page of every chapter is answered for every page — which is what a
     * measurement that took this shortcut used to do, leaving the reader
     * looking at an open spread numbered `1` and nothing. */
    const stamp = `${revisedRef.current}|${width}|${gap}|${height}|${leaves}`;
    const found = foundRef.current;
    const reused = found && stamp === stampRef.current ? found : null;
    if (reused) {
      geomRef.current.columns = reused.columns;
      geomRef.current.pages = reused.pages;
    }

    settledRef.current = false;
    gestureRef.current?.reset();
    place(placedRef.current);

    const total = mapRef.current.text.length;
    const settle = () => {
      cancelAnimationFrame(settleRef.current);
      settleRef.current = requestAnimationFrame(() => {
        settledRef.current = true;
      });
    };

    if (reused) {
      settle();
      layoutRef.current({
        pages: reused.pages,
        length: total,
        marks: reused.marks,
        leaves,
        columns: reused.columns,
      });
      return;
    }
    stampRef.current = stamp;

    const stripBox = flow.getBoundingClientRect();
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

    /* Every leaf's first character, found here and never again. This is the
     * whole reason a turn can be free: the reading page asks for the offset of
     * the leaf it has just landed on, and the answer is already written down. */
    boundsRef.current = boundsFor(pages, leaves, columns, total, (offset) =>
      columnAt(offset, stripBox.left),
    );

    const boxes = markBoxes(flow, stripBox, geomRef.current);

    // The reader keeps their sentence across a re-setting of the type, and that
    // includes the spread being turned on or off under them.
    const held =
      total > 0
        ? Math.min(Math.floor(columnAt(heldRef.current, stripBox.left) / leaves), pages - 1)
        : 0;
    place(held);
    foundRef.current = { columns, pages, marks: boxes };
    settle();

    layoutRef.current({ pages, length: total, marks: boxes, leaves, columns });
  }, [columnAt, place]);

  /** A re-measure that cannot trust what the last one found. */
  const remeasure = useCallback(() => {
    revisedRef.current += 1;
    measure();
  }, [measure]);

  /** The first character of a leaf: a lookup, and never a measurement. */
  const offsetOfPage = useCallback((target: number): number => {
    const { pages } = geomRef.current;
    const bounds = boundsRef.current;
    const wanted = Math.max(0, Math.min(target, pages - 1));
    const at = bounds[wanted] ?? 0;
    if (wanted === placedRef.current) heldRef.current = at;
    return at;
  }, []);

  /** And its inverse, over the same table: the last leaf that begins at or
   * before this character. */
  const pageOf = useCallback((offset: number): number => {
    const bounds = boundsRef.current;
    let lo = 0;
    let hi = Math.min(geomRef.current.pages, bounds.length) - 1;
    if (hi <= 0) return 0;
    while (lo < hi) {
      const mid = (lo + hi + 1) >> 1;
      if ((bounds[mid] ?? 0) <= offset) lo = mid;
      else hi = mid - 1;
    }
    return lo;
  }, []);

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

  /* The hint, and the one thing the page around this surface still has to be
   * left to do.
   *
   * This listener is attached before the engine's — effects run in the order
   * their hooks were declared — so it sees every wheel event first. Where this
   * surface can answer the gesture itself it stops the event travelling any
   * further, because the reading page has a wheel handler of its own and two
   * handlers would turn two pages. At the ends of the chapter it cannot answer:
   * there is no leaf that way, the engine rubber-bands, and the event is let
   * through so that the page around it steps to the next chapter, which is the
   * only thing that knows how.
   *
   * `will-change` goes on here, from an event, and comes off from the engine's
   * `onRest` or from a press that turned out to be a tap. */
  useEffect(() => {
    const frame = frameRef.current;
    if (!frame) return;
    let quiet = 0;
    const onWheel = (event: WheelEvent) => {
      const horizontal = Math.abs(event.deltaX) > Math.abs(event.deltaY);
      const delta = horizontal ? event.deltaX : event.deltaY;
      if (delta === 0) return;
      if (!canTurn(delta > 0 ? 1 : -1)) {
        /* There is no leaf that way. The rest of this gesture belongs to the
         * page around this surface — it is the only thing that knows there is
         * another chapter — and none of it belongs here, or the chapter it
         * steps to would lose its first page to the tail of the same flick.
         * The engine still sees it and still rubber-bands, because `canTurn`
         * says no in both directions until the hand stops. */
        givenRef.current = true;
        window.clearTimeout(quiet);
        quiet = window.setTimeout(() => {
          givenRef.current = false;
        }, GESTURE_END);
        return;
      }
      event.stopPropagation();
      // A gesture may carry the page a whole leaf, so the deck has to hold one
      // either side of the leaf on the glass before it starts.
      reanchor();
      hint(true);
    };
    const onDown = (event: PointerEvent) => {
      // What the engine's own `claim` takes. A mouse drag across prose is a
      // selection, and promoting the deck for it would be a repaint for
      // nothing.
      if (event.pointerType === "mouse") return;
      reanchor();
      hint(true);
    };
    const onUp = () => {
      if (!gestureRef.current?.busy()) hint(false);
    };
    frame.addEventListener("wheel", onWheel, { passive: true });
    frame.addEventListener("pointerdown", onDown);
    window.addEventListener("pointerup", onUp);
    window.addEventListener("pointercancel", onUp);
    return () => {
      frame.removeEventListener("wheel", onWheel);
      frame.removeEventListener("pointerdown", onDown);
      window.removeEventListener("pointerup", onUp);
      window.removeEventListener("pointercancel", onUp);
      window.clearTimeout(quiet);
      givenRef.current = false;
    };
  }, [canTurn, hint, reanchor]);

  const options = (optionsRef.current ??= {
    surface: frameRef,
    width: 0,
    write,
    onTurn,
    canTurn,
    onRest,
  });
  options.write = write;
  options.onTurn = onTurn;
  options.canTurn = canTurn;
  options.onRest = onRest;
  const gesture = useTurnGesture(options);
  gestureRef.current = gesture;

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
    remeasure();
  }, [html, marks, numbered, remeasure]);

  useLayoutEffect(() => {
    remeasure();
  }, [revision, remeasure]);

  /* settings.spread, however it reaches this surface. Toggled while reading it
   * is only another reflow, and a reflow already keeps the reader's place. */
  useLayoutEffect(() => {
    allowRef.current = allowed(spread);
    remeasure();
  }, [spread, remeasure]);

  useEffect(() => {
    if (typeof MutationObserver === "undefined") return;
    const observer = new MutationObserver(() => {
      const next = allowed(spread);
      if (next === allowRef.current) return;
      allowRef.current = next;
      remeasure();
    });
    observer.observe(document.documentElement, {
      attributes: true,
      attributeFilter: ["data-spread"],
    });
    return () => observer.disconnect();
  }, [spread, remeasure]);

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
      if (live) remeasure();
    });
    return () => {
      live = false;
    };
  }, [remeasure]);

  /* The page prop, which is React's opinion of where the reader is.
   *
   * A step of one leaf is a turn and is run by the same engine a flick runs
   * through, so a key and a trackpad produce the same motion and either can
   * interrupt the other. Anything else — a jump, a reflow that moved the
   * reader, a chapter — is not a turn and lands with no motion at all. A turn
   * this effect asks for is silent: the page prop is already the answer, and
   * telling it again would be a second render for nothing. */
  useLayoutEffect(() => {
    if (page === placedRef.current) return;
    const delta = page - placedRef.current;
    const direction: TurnDirection | 0 = delta === 1 ? 1 : delta === -1 ? -1 : 0;
    if (settledRef.current && direction !== 0) {
      // The deck has to hold the leaf being turned to before the turn starts.
      reanchor();
      silentRef.current = true;
      const turned = gesture.turn(direction);
      silentRef.current = false;
      if (turned) return;
    }
    gesture.reset();
    place(page);
  }, [page, place, gesture, reanchor]);

  useEffect(() => {
    const region = frameRef.current?.closest(".reader");
    return () => {
      cancelAnimationFrame(settleRef.current);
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

/** Steps of a search between two forced bisections. Interpolation alone can be
 * fooled by a chapter of very uneven pages; bisection alone is fifteen probes
 * every time. Two guesses and a halving keeps the good case at three or four
 * and the bad case logarithmic. */
const BISECT_EVERY = 3;

/**
 * The first character of every leaf, resolved once, here, and never again.
 *
 * This is the whole reason a turn can be free. The reading page asks for the
 * offset of the leaf it has just landed on — it is how the reader's place
 * survives a re-setting of the type — and that question used to be answered by
 * a binary search over range boxes, fifteen forced layouts of the entire column
 * strip, on the frame path of every turn. Answered here it costs nothing a turn
 * can feel: this runs inside a measurement, in the same batch that is already
 * reading the layout for the geometry and the marks.
 *
 * Both searches below lean on the same fact: the column a character sits in
 * never decreases as the character moves through the chapter, and it rises very
 * nearly in step with it, because a page holds about as many characters as the
 * page before it. So each leaf is looked for where the leaf before it says it
 * should be — one guess, checked, then a bracket that closes by interpolation
 * rather than by halving. A chapter costs a handful of probes a page instead of
 * a search's worth.
 *
 * `columnAt` is the only thing here that touches the layout.
 */
function boundsFor(
  pages: number,
  leaves: number,
  columns: number,
  total: number,
  columnAt: (offset: number) => number,
): number[] {
  const bounds = new Array<number>(Math.max(1, pages)).fill(0);
  if (pages <= 1 || total <= 1 || leaves <= 0) return bounds;

  const last = total - 1;
  /** Characters a leaf runs to, as the chapter as a whole would have it. Kept
   * up to date from the leaves actually resolved, so a chapter of short pages
   * converges after the first one rather than guessing long every time. */
  let stride = Math.max(8, Math.ceil((total / Math.max(1, columns)) * leaves));
  let previous = 0;

  for (let p = 1; p < pages; p++) {
    const target = p * leaves;
    if (previous >= last) {
      bounds[p] = last;
      continue;
    }
    /* The bracket: `a` is known to sit before the leaf and `b` on or after it.
     * `a` starts at the leaf before this one, whose column is known exactly
     * without asking, and `b` is looked for a stride further on. */
    let a = previous;
    let colA = target - leaves;
    let b = Math.min(last, previous + stride);
    let colB = columnAt(b);
    let reach = stride;
    while (colB < target && b < last) {
      a = b;
      colA = colB;
      reach *= 2;
      b = Math.min(last, b + reach);
      colB = columnAt(b);
    }

    let steps = 0;
    while (b - a > 1) {
      let guess: number;
      if (++steps % BISECT_EVERY === 0 || colB <= colA) {
        guess = (a + b) >> 1;
      } else {
        /* Aimed half a column short of the target, which is what keeps this
         * from degenerating. A column is a plateau: interpolating at the
         * target itself, when `b` already sits on it, always guesses `b` and
         * the bracket closes one character at a time — a search that took
         * three probes takes three hundred. */
        guess = a + Math.round(((target - 0.5 - colA) / (colB - colA)) * (b - a));
        if (guess <= a) guess = a + 1;
        if (guess >= b) guess = b - 1;
      }
      const column = columnAt(guess);
      if (column >= target) {
        b = guess;
        colB = column;
      } else {
        a = guess;
        colA = column;
      }
    }

    bounds[p] = b;
    // Halfway between what this leaf actually ran to and what was expected, so
    // one unusual page — a chapter opening, a plate — does not throw the next.
    stride = Math.max(8, Math.round((b - previous + stride) / 2));
    previous = b;
  }

  // A leaf that never gained a character of its own — an empty tail column —
  // begins where the leaf before it does, so every page this chapter has still
  // has an offset and the table never goes backwards.
  for (let p = 1; p < pages; p++) {
    const before = bounds[p - 1] ?? 0;
    if ((bounds[p] ?? 0) < before) bounds[p] = before;
  }
  return bounds;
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
