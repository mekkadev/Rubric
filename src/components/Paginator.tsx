/* Pagination by CSS multi-column. A "leaf" is one page, or the two pages of an
 * open spread; everything outside this file counts in leaves. Positions are
 * character offsets into the chapter's visible text, which survive a reflow;
 * page numbers do not.
 *
 * Two invariants hold the turn's frame budget, and both are easy to break:
 *
 * 1. The column strip is tens of thousands of pixels wide, so it never moves
 *    during a turn. It sits in a deck exactly WINDOW leaves wide and only the
 *    deck's origin is animated; the strip catches up in `reanchor`, at rest.
 *    `anchoredRef` is the leaf the strip is set for and `placedRef` the leaf on
 *    the glass — between a commit and the rest they differ by one, and `base`
 *    carries exactly that difference so the two writes cancel on screen.
 *
 * 2. Nothing on the frame path reads the layout. All geometry is measured in
 *    `measure` and cached, and the first character of every leaf is resolved
 *    there too, so `offsetForPage` and `pageForOffset` are table lookups. */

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
const FOLD_BASELINES = 2;
/** The trim margin against the fold margin: the 1.618 of the Van de Graaf
 * canon. */
const TRIM_RATIO = 1.618;
/** Damping ratio, a touch under one so the arriving page settles rather than
 * stops. Sized against `--turn-duration`. */
const TURN_DAMPING = 0.82;
/** A pause this long ends one two-finger gesture. Must stay the same figure the
 * turn engine reads a trackpad's ending with. */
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
  length: number;
  marks: MarkBox[];
  leaves?: number;
  /** Pages the chapter runs to: `pages` × `leaves` but for the last. */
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

/** What a reading surface offers the page around it. Scroller implements it
 * too, so the reading page can hold either without knowing which. */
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
  /** The surface moved of its own accord. Pagination calls this the moment a
   * gesture commits, before the page has finished arriving; scrolling calls it
   * on every screenful the reader's hand carries it to. */
  onPage?: (page: number) => void;
  /** Whether two pages may be set at once where the window is wide enough.
   * Left out, the document element's `data-spread` decides; failing that, the
   * width alone. */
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
  /** First character of each leaf, resolved whole once per re-setting of the
   * type so that nothing has to be measured to answer a turn. */
  const boundsRef = useRef<number[]>([0]);
  const placedRef = useRef(page);
  /** The leaf the strip is set for: the deck's middle slot. Equal to
   * `placedRef` at rest, one behind it while a committed turn is arriving. */
  const anchoredRef = useRef(page);
  /** The first character of the leaf in hand; a re-setting of the type finds
   * the leaf again from this rather than from a page number. */
  const heldRef = useRef(0);
  const allowRef = useRef(true);
  const chapterRef = useRef<string | null>(null);
  /** Bumped by everything that can change a line break without changing the
   * frame: a chapter, a mark, a face, a size, the spread, a font arriving. */
  const revisedRef = useRef(0);
  const stampRef = useRef("");
  /** What the last full measurement found, so a resize that changed no geometry
   * does not have to find it again. */
  const foundRef = useRef<{ columns: number; pages: number; marks: MarkBox[] } | null>(null);
  // False from a re-measure until the next frame, so a reflow never animates.
  const settledRef = useRef(false);
  const settleRef = useRef(0);
  const layoutRef = useRef(onLayout);
  layoutRef.current = onLayout;
  const pagedRef = useRef(onPage);
  pagedRef.current = onPage;

  /** Where the deck sits with the leaf square in the frame: −step when the strip
   * is anchored under it, one step further out while a committed turn arrives.
   * The gesture's offset is added to it and nothing else ever is. */
  const baseRef = useRef(0);
  const hintedRef = useRef(false);
  /** Set while running a turn the `page` prop already knows about, so the page
   * around this one is not told about it twice. */
  const silentRef = useRef(false);
  /** Set for the rest of a gesture that ran off the end of the chapter: the
   * reading page steps the chapter, and this surface must not also take a leaf
   * out of the new one. */
  const givenRef = useRef(false);
  const gestureRef = useRef<TurnGesture | null>(null);
  /* One options object for the life of the surface: a measurement writes the
   * new step and springs straight into it without re-rendering, and the engine
   * reads it at the moment of the event. */
  const optionsRef = useRef<TurnGestureOptions | null>(null);

  /** The folio of each page of the leaf in hand. Written, not rendered: a turn
   * must not wait on React. The recto is left blank where the chapter ends on
   * the verso. */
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

  /** The compositor hint, on for the length of a gesture and off after. The
   * only property other than the transform this file writes, and never from a
   * frame callback. */
  const hint = useCallback((on: boolean) => {
    const deck = deckRef.current;
    if (!deck || hintedRef.current === on) return;
    hintedRef.current = on;
    deck.style.willChange = on ? "transform" : "auto";
  }, []);

  /** All a frame may do: one transform, no reads, no other property, no React. */
  const write = useCallback((offset: number, _phase: TurnPhase) => {
    const deck = deckRef.current;
    if (!deck) return;
    deck.style.transform = `translate3d(${baseRef.current + offset}px, 0, 0)`;
  }, []);

  /** Put the strip back under the leaf on the glass. Nothing on screen moves —
   * the deck's origin moves back by exactly what the strip moved forward, in
   * the same task — but three leaves of type repaint, which is the most
   * expensive thing here. Never call it while the page is moving. */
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

  /** The turn has committed. The leaf being entered is already in the deck, so
   * the deck's origin takes the step and nothing repaints; the strip catches up
   * at `onRest`. The page around this one is told now, not when the spring
   * finishes. */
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

  const onRest = useCallback(() => {
    reanchor();
    hint(false);
  }, [hint, reanchor]);

  /** Whether there is another leaf that way, and whether this gesture is still
   * this surface's to answer. */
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

  /** Which column a character sits in, measured against the strip's own left
   * edge: the strip and the character move together under both transforms, so
   * the difference between them holds whatever either is doing. `origin` is one
   * read of the strip's box, reused across a whole search. */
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

    /* The gauge is set to `var(--measure)` and nothing else, so its width is the
     * column a page owes the reader. The frame's own width cannot answer that:
     * on a single page the frame *is* the measure, and asking it would say a
     * spread never fits. */
    const gauged = gaugeRef.current?.getBoundingClientRect().width ?? 0;
    const asked = gauged > 0 ? gauged : frameBox.width;
    const gaugedFloor = floorRef.current?.getBoundingClientRect().width ?? 0;
    const floor = gaugedFloor > 0 ? Math.min(gaugedFloor, asked) : asked;

    /* Two pages wherever each can still hold the floor measure — about the
     * fifty-five characters of a printed octavo. Testing against the asked
     * measure instead meant a spread never appeared on a 14-inch screen. The
     * measure is never narrowed past the floor to make a second column fit. */
    const inner = baseline * FOLD_BASELINES;
    const fold = inner * 2;
    const trim = inner * TRIM_RATIO;
    const room = roomFor(frame, frameBox.width);
    const margins = fold + trim * 2;
    const each = (room - margins) / 2;
    const two = allowRef.current && each >= floor;
    const leaves = two ? 2 : 1;

    const width = Math.max(1, Math.floor(two ? Math.min(asked, each) : frameBox.width));
    const gap = Math.round(two ? fold : leading);
    const unit = width + gap;
    const step = unit * leaves;
    // A spread carries a folio on each page, so the type stops one line short of
    // the foot and the numbers stand in the space it leaves.
    const band = two ? leading : 0;
    // Whole lines only, so text sits on the baseline grid and no line is cut in
    // half by the bottom of the frame.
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

    /* All the gesture engine is ever told: how far one leaf is, and the two
     * springs. It never measures anything itself. */
    const options = optionsRef.current;
    if (options) {
      options.width = step;
      options.spring = springFor(turnMs, TURN_DAMPING);
      options.edgeSpring = springFor(turnMs, 1);
    }

    /* A resize that did not change the column geometry cannot have changed a
     * line break, so the boundaries and marks below need not be found again.
     * Everything that could change a line break without changing the geometry
     * bumps the revision in the stamp.
     *
     * It must be settled here, before `place`: placing writes the folios, and a
     * folio asks the column count. Answered against the `columns: 1` the
     * geometry was just reset to, every leaf reads as the chapter's last and a
     * spread comes out numbered `1` and blank. */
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

    boundsRef.current = boundsFor(pages, leaves, columns, total, (offset) =>
      columnAt(offset, stripBox.left),
    );

    const boxes = markBoxes(flow, stripBox, geomRef.current);

    // The reader keeps their sentence across a re-setting of the type, the
    // spread being turned on or off under them included.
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

  /** Its inverse over the same table: the last leaf beginning at or before this
   * character. */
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

  /* This listener must stay declared before `useTurnGesture` below: effects run
   * in hook order, so it sees every wheel event first. Where this surface can
   * answer the gesture it stops the event, because the reading page has a wheel
   * handler of its own and two handlers would turn two pages. At the ends of a
   * chapter it lets the event through, so the page can step to the next one. */
  useEffect(() => {
    const frame = frameRef.current;
    if (!frame) return;
    let quiet = 0;
    const onWheel = (event: WheelEvent) => {
      const horizontal = Math.abs(event.deltaX) > Math.abs(event.deltaY);
      const delta = horizontal ? event.deltaX : event.deltaY;
      if (delta === 0) return;
      if (!canTurn(delta > 0 ? 1 : -1)) {
        /* The rest of this gesture belongs to the reading page, or the chapter
         * it steps to would lose its first page to the tail of the same flick.
         * The engine still rubber-bands, because `canTurn` now says no in both
         * directions until the hand stops. */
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
      // Matches the engine's own `claim`: a mouse drag across prose is a
      // selection, and promoting the deck for it would repaint for nothing.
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

  /* Both the frame and the page it sits on. The frame alone is not enough: on a
   * spread it is held to the spread's width, so a window narrowing past the
   * threshold changes the page around it without changing the frame at all. */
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

  /* A step of one leaf goes through the same engine a flick does, so a key and
   * a trackpad produce the same motion and either can interrupt the other.
   * Anything further — a jump, a chapter, a reflow that moved the reader —
   * lands with no motion. A turn asked for here is silent: the `page` prop is
   * already the answer. */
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
      {/* Draws nothing: these hold the asked measure and the floor measure as
        * live lengths, for the spread threshold. */}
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
 * every time. */
const BISECT_EVERY = 3;

/**
 * The first character of every leaf. Call only from inside a measurement:
 * `columnAt` touches the layout.
 *
 * Both searches lean on the column of a character being non-decreasing in the
 * character, and rising very nearly in step with it. So each leaf is looked for
 * where the one before it says it should be, and the bracket closes by
 * interpolation rather than halving.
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
  /** Characters a leaf runs to, kept up to date from the leaves resolved so
   * far. */
  let stride = Math.max(8, Math.ceil((total / Math.max(1, columns)) * leaves));
  let previous = 0;

  for (let p = 1; p < pages; p++) {
    const target = p * leaves;
    if (previous >= last) {
      bounds[p] = last;
      continue;
    }
    /* `a` sits before the leaf and `b` on or after it. `a` starts at the leaf
     * before this one, whose column is known without asking. */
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
        /* Aimed half a column short of the target. A column is a plateau:
         * interpolating at the target itself, when `b` already sits on it,
         * always guesses `b` and the bracket closes one character at a time. */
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

/** Whether a spread is permitted: the prop, then `data-spread` on the document
 * element, then yes. */
function allowed(given: boolean | undefined): boolean {
  if (given !== undefined) return given;
  if (typeof document === "undefined") return true;
  return document.documentElement.dataset.spread !== "false";
}

/** How much paper the reading page has across it. Read from the page, not the
 * frame: on a single page the frame is exactly the measure, and asking it would
 * answer that a spread never fits. */
function roomFor(frame: HTMLElement, fallback: number): number {
  const region = frame.closest(".reader");
  if (!(region instanceof HTMLElement)) return fallback;
  const style = getComputedStyle(region);
  const pad = parseFloat(style.paddingLeft) + parseFloat(style.paddingRight);
  const room = region.clientWidth - (Number.isFinite(pad) ? pad : 0);
  return room > 0 ? room : fallback;
}

/** Publish the spread's width so the running head and foot strip end where the
 * trim margins begin. Written only when it differs, or the ResizeObserver above
 * loops; the comparison is against the element rather than a remembered value,
 * which a remount would leave stale. */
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

/** Offset of a DOM position, as the browser hands them out in a Selection. */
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

/** What the last turn cost, in milliseconds between presented frames. */
export interface TurnFrames {
  durations: number[];
  longFrames: number[];
  /** The display's own interval, as observed: 8.3 on ProMotion, 16.7 on 60 Hz. */
  median: number;
  worst: number;
  /** Frames that ran half again past the display's own interval. */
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
