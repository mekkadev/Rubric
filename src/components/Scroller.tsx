/* The other way to read: one continuous column, scrolled.
 *
 * Settings.flow decides which surface the reading page holds. This one is the
 * counterpart of the paginator and answers exactly the same handle, so the page
 * around it — folio, marginalia, progress — does not know which it has.
 *
 * The chapter is set once, at the same measure, in a scroll container. Nothing
 * here animates: the scrolling is the platform's own, which is what gives the
 * rubber-band at the ends of a chapter and the momentum of a trackpad. A page
 * step from the keyboard moves by one screenful and lands at once — a cut, as
 * DESIGN §7 asks of anything that is not one of the three animations.
 *
 * POSITION
 *
 * A "page" here is a screenful: the same integer the paginator deals in, so
 * turn, Home, End and the folio all keep working. The reader is free to stop
 * between two of them, so the surface reports the screenful it has arrived at
 * through `onPage`, and answers `offsetForPage` for the current screenful from
 * the true scroll position rather than from a multiple of it.
 *
 * Geometry is measured once per reflow and cached. Character positions are read
 * from Ranges only when the reader has stopped moving — never inside a scroll
 * frame — and the offset the reader stopped at is kept so a change of face or
 * window can put them back on the same line. */

import {
  forwardRef,
  useCallback,
  useEffect,
  useImperativeHandle,
  useLayoutEffect,
  useRef,
} from "react";
import {
  applyMarks,
  buildMap,
  EMPTY_MAP,
  readBaseline,
  readSelectionIn,
  rectFor,
  type MarkBox,
  type SurfaceHandle,
  type SurfaceProps,
  type TextMap,
} from "./Paginator";

/** A pause this long means the reader has stopped scrolling. */
const SETTLE = 140;

interface Geometry {
  /** One screenful of travel, snapped to whole lines. */
  step: number;
  baseline: number;
  pages: number;
  /** Furthest the container can scroll. */
  end: number;
}

export const Scroller = forwardRef<SurfaceHandle, SurfaceProps>(function Scroller(
  { html, lang, marks, page, numbered, revision, onLayout, onPage },
  ref,
) {
  const scrollRef = useRef<HTMLDivElement | null>(null);
  const flowRef = useRef<HTMLDivElement | null>(null);
  const mapRef = useRef<TextMap>(EMPTY_MAP);
  const geomRef = useRef<Geometry>({ step: 1, baseline: 15.5, pages: 1, end: 0 });
  /** The screenful last reported, so a position the reader reached themselves
   * is never scrolled to a second time. */
  const shownRef = useRef(page);
  /** First character on screen, kept across a reflow. */
  const anchorRef = useRef(0);
  /** The last position the reading page asked the screenful of — a restored
   * place, a jump from the palette, a switch out of pagination. If it then
   * asks for that screenful, it means that character, not the round number of
   * screenfuls above it. */
  const askedRef = useRef<{ page: number; offset: number } | null>(null);
  const layoutRef = useRef(onLayout);
  layoutRef.current = onLayout;
  const onPageRef = useRef(onPage);
  onPageRef.current = onPage;

  /** Distance from the top of the chapter to the character at `offset`. */
  const yOf = useCallback((offset: number, basis: number): number | null => {
    const map = mapRef.current;
    const total = map.text.length;
    if (total === 0) return null;
    const rect = rectFor(map, Math.max(0, Math.min(offset, total - 1)));
    return rect ? rect.top + basis : null;
  }, []);

  /** First character at or below `y`. */
  const offsetAtY = useCallback(
    (y: number): number => {
      const total = mapRef.current.text.length;
      const el = scrollRef.current;
      if (total === 0 || !el) return 0;
      const basis = scrollBasis(el);
      let lo = 0;
      let hi = total - 1;
      let best = 0;
      while (lo <= hi) {
        const mid = (lo + hi) >> 1;
        const top = yOf(mid, basis);
        if (top === null || top >= y - 0.5) {
          best = mid;
          hi = mid - 1;
        } else {
          lo = mid + 1;
        }
      }
      return best;
    },
    [yOf],
  );

  const pageOf = useCallback(
    (offset: number): number => {
      const el = scrollRef.current;
      if (!el) return 0;
      const { step, pages } = geomRef.current;
      const y = yOf(offset, scrollBasis(el));
      if (y === null || step <= 0) return 0;
      return Math.max(0, Math.min(Math.floor(y / step), pages - 1));
    },
    [yOf],
  );

  const measure = useCallback(() => {
    const el = scrollRef.current;
    const flow = flowRef.current;
    if (!el || !flow) return;

    const baseline = readBaseline(el);
    const leading = baseline * 2;
    const view = el.clientHeight;
    // Whole lines, so a screenful step never cuts a line in half and always
    // leaves the last line of the old screen as the first of the new.
    const step = Math.max(leading, Math.floor(view / leading) * leading);
    const end = Math.max(0, el.scrollHeight - view);
    const pages = Math.max(1, Math.floor(end / step) + 1);
    geomRef.current = { step, baseline, pages, end };

    // Put the reader back on the line they were on before the reflow.
    const anchor = anchorRef.current;
    if (anchor > 0) {
      const y = yOf(anchor, scrollBasis(el));
      if (y !== null) el.scrollTop = Math.max(0, Math.min(y, end));
    }
    shownRef.current = Math.max(0, Math.min(Math.floor(el.scrollTop / step), pages - 1));

    layoutRef.current({
      pages,
      length: mapRef.current.text.length,
      marks: markBoxes(flow, el, geomRef.current),
    });

    // The reading page answers a measurement by naming the character it wants
    // at the top — the place it was restored to, or the one it was reading in
    // the other mode. Land on that character, not on the screenful holding it.
    const asked = askedRef.current;
    if (asked) {
      const y = yOf(asked.offset, scrollBasis(el));
      if (y !== null) el.scrollTop = Math.max(0, Math.min(y, end));
      shownRef.current = Math.max(0, Math.min(Math.floor(el.scrollTop / step), pages - 1));
      anchorRef.current = asked.offset;
    }
  }, [yOf]);

  useImperativeHandle(
    ref,
    (): SurfaceHandle => ({
      pageForOffset: (offset) => {
        const at = pageOf(offset);
        askedRef.current = { page: at, offset };
        return at;
      },
      offsetForPage: (target) => {
        const el = scrollRef.current;
        if (!el) return 0;
        const { step, pages } = geomRef.current;
        const wanted = Math.max(0, Math.min(target, pages - 1));
        // Where the reader actually is, not where the screenful begins.
        const y = wanted === shownRef.current ? el.scrollTop : wanted * step;
        const at = offsetAtY(y);
        if (wanted === shownRef.current) anchorRef.current = at;
        return at;
      },
      textLength: () => mapRef.current.text.length,
      readSelection: () => readSelectionIn(flowRef.current, mapRef.current),
    }),
    [offsetAtY, pageOf],
  );

  useLayoutEffect(() => {
    const flow = flowRef.current;
    if (!flow) return;
    flow.innerHTML = html;
    applyMarks(flow, marks, numbered);
    mapRef.current = buildMap(flow);
    // A different chapter starts at its own beginning; the reading page tells
    // the surface where to go once it has been measured.
    anchorRef.current = 0;
    const el = scrollRef.current;
    if (el) el.scrollTop = 0;
    measure();
  }, [html, marks, numbered, measure]);

  useLayoutEffect(() => {
    measure();
  }, [revision, measure]);

  useEffect(() => {
    const el = scrollRef.current;
    if (!el || typeof ResizeObserver === "undefined") return;
    const observer = new ResizeObserver(() => measure());
    observer.observe(el);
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

  useEffect(() => {
    const el = scrollRef.current;
    if (!el) return;
    let frame = 0;
    let idle = 0;

    const onScroll = () => {
      // The reader has taken over; nothing asked for earlier still applies.
      askedRef.current = null;
      if (!frame) {
        frame = requestAnimationFrame(() => {
          frame = 0;
          // scrollTop is not a layout read: the engine keeps it current, so
          // asking for it forces nothing.
          const { step, pages } = geomRef.current;
          const at = Math.max(0, Math.min(Math.floor(el.scrollTop / step), pages - 1));
          if (at === shownRef.current) return;
          shownRef.current = at;
          onPageRef.current?.(at);
        });
      }
      // Character positions cost Range measurements, so they wait until the
      // hand is off the trackpad.
      window.clearTimeout(idle);
      idle = window.setTimeout(() => {
        anchorRef.current = offsetAtY(el.scrollTop);
      }, SETTLE);
    };

    // The reading page turns a two-finger swipe into a page turn. In this mode
    // the swipe is the scroll itself, and the platform is better at it than we
    // are, so the event stops here.
    const onWheel = (event: WheelEvent) => event.stopPropagation();

    el.addEventListener("scroll", onScroll, { passive: true });
    el.addEventListener("wheel", onWheel, { passive: true });
    return () => {
      el.removeEventListener("scroll", onScroll);
      el.removeEventListener("wheel", onWheel);
      cancelAnimationFrame(frame);
      window.clearTimeout(idle);
    };
  }, [offsetAtY]);

  useLayoutEffect(() => {
    const el = scrollRef.current;
    if (!el) return;
    const asked = askedRef.current;
    askedRef.current = null;
    const delta = page - shownRef.current;
    if (delta === 0 && !(asked && asked.page === page)) return;
    const { step, end, pages } = geomRef.current;
    // A step of one moves by a screenful from wherever the reader stopped,
    // rather than snapping to a multiple of it first.
    const to =
      asked && asked.page === page
        ? (yOf(asked.offset, scrollBasis(el)) ?? page * step)
        : delta === 1
          ? el.scrollTop + step
          : delta === -1
            ? el.scrollTop - step
            : page * step;
    el.scrollTop = Math.max(0, Math.min(to, end));
    const at = Math.max(0, Math.min(Math.floor(el.scrollTop / step), pages - 1));
    shownRef.current = at;
    if (at !== page) onPageRef.current?.(at);
  }, [page]);

  return (
    <div className="reader__scroll" ref={scrollRef}>
      <div className="reader__flow reader__flow--scroll" ref={flowRef} lang={lang ?? undefined} />
    </div>
  );
});

/** Add this to a client rectangle's top to get its distance from the top of the
 * chapter. One read, used for a whole batch of measurements. */
function scrollBasis(el: HTMLElement): number {
  return el.scrollTop - el.getBoundingClientRect().top;
}

function markBoxes(flow: HTMLElement, el: HTMLElement, geom: Geometry): MarkBox[] {
  const { step, baseline, pages } = geom;
  const basis = scrollBasis(el);
  const seen = new Set<string>();
  const boxes: MarkBox[] = [];
  flow.querySelectorAll<HTMLElement>("mark[data-mark]").forEach((element) => {
    const id = element.dataset.mark;
    if (!id || seen.has(id)) return;
    seen.add(id);
    const y = element.getBoundingClientRect().top + basis;
    const at = Math.max(0, Math.min(Math.floor(y / step), pages - 1));
    boxes.push({ id, page: at, top: Math.round((y - at * step) / baseline) * baseline });
  });
  return boxes;
}
