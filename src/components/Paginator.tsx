/* Pagination by CSS multi-column.
 *
 * The chapter is laid out in columns exactly as wide as the text area; the
 * frame clips all but one of them and the flow slides sideways to turn. Nothing
 * scrolls.
 *
 * Every position is addressed as a character offset into the chapter's visible
 * text — the concatenation of its text nodes, in document order. Page numbers
 * are a property of the current layout and do not survive a change of window,
 * face or size; offsets do. */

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

export interface MarkBox {
  id: string;
  page: number;
  /** Distance from the top of the text area, snapped to the baseline grid. */
  top: number;
}

export interface Layout {
  pages: number;
  /** Characters in the chapter's visible text. */
  length: number;
  marks: MarkBox[];
}

/** A live selection, ready to become a mark. `x`/`y` are client coordinates. */
export interface Selected {
  start: number;
  end: number;
  text: string;
  x: number;
  y: number;
}

export interface PaginatorHandle {
  pageForOffset(offset: number): number;
  offsetForPage(page: number): number;
  textLength(): number;
  readSelection(): Selected | null;
}

interface Props {
  html: string;
  lang: string | null;
  marks: Highlight[];
  page: number;
  /** Narrow window: marks carry a reference number in the text. */
  numbered: boolean;
  /** Changes whenever the typography changes, forcing a re-measure. */
  revision: string;
  onLayout: (layout: Layout) => void;
}

interface TextMap {
  nodes: Text[];
  starts: number[];
  text: string;
}

const EMPTY: TextMap = { nodes: [], starts: [], text: "" };

export const Paginator = forwardRef<PaginatorHandle, Props>(function Paginator(
  { html, lang, marks, page, numbered, revision, onLayout },
  ref,
) {
  const frameRef = useRef<HTMLDivElement | null>(null);
  const flowRef = useRef<HTMLDivElement | null>(null);
  const mapRef = useRef<TextMap>(EMPTY);
  const geomRef = useRef({ width: 0, gap: 0, pages: 1, baseline: FALLBACK_BASELINE });
  const pageRef = useRef(page);
  // False from a re-measure until the next frame, so a reflow never animates.
  const settledRef = useRef(false);
  const layoutRef = useRef(onLayout);
  layoutRef.current = onLayout;

  const pageOf = useCallback((offset: number): number => {
    const flow = flowRef.current;
    const rect = flow ? rectFor(mapRef.current, offset) : null;
    if (!flow || !rect) return 0;
    const { width, gap, pages } = geomRef.current;
    const step = width + gap;
    if (step <= 0) return 0;
    const x = rect.left - flow.getBoundingClientRect().left;
    return Math.max(0, Math.min(Math.floor((x + 1) / step), pages - 1));
  }, []);

  const place = useCallback((target: number, animate: boolean) => {
    const flow = flowRef.current;
    if (!flow) return;
    const { width, gap } = geomRef.current;
    flow.style.transition = animate
      ? `transform var(--turn-duration) ${TURN_EASING}`
      : "none";
    flow.style.transform = `translateX(${-target * (width + gap)}px)`;
  }, []);

  const measure = useCallback(() => {
    const frame = frameRef.current;
    const flow = flowRef.current;
    if (!frame || !flow) return;

    const baseline = readBaseline(frame);
    const leading = baseline * 2;
    const box = frame.getBoundingClientRect();
    const width = Math.max(1, Math.floor(box.width));
    const gap = Math.round(leading);
    // Snap the column to whole lines so text sits on the baseline grid and no
    // line is cut in half by the bottom of the frame.
    const height = Math.max(leading, Math.floor(box.height / leading) * leading);

    flow.style.width = `${width}px`;
    flow.style.height = `${height}px`;
    flow.style.columnWidth = `${width}px`;
    flow.style.columnGap = `${gap}px`;

    geomRef.current = { width, gap, baseline, pages: 1 };
    const step = width + gap;
    let pages = Math.max(1, Math.round((flow.scrollWidth + gap) / step));
    geomRef.current.pages = pages;
    // scrollWidth is unreliable across engines for overflow columns; the last
    // character's own position is not.
    const total = mapRef.current.text.length;
    if (total > 0) {
      geomRef.current.pages = Number.MAX_SAFE_INTEGER;
      pages = Math.max(pages, pageOf(total - 1) + 1);
      geomRef.current.pages = pages;
    }

    settledRef.current = false;
    place(pageRef.current, false);
    requestAnimationFrame(() => {
      settledRef.current = true;
    });

    layoutRef.current({
      pages,
      length: total,
      marks: markBoxes(flow, width, gap, baseline),
    });
  }, [pageOf, place]);

  useImperativeHandle(
    ref,
    (): PaginatorHandle => ({
      pageForOffset: (offset) => pageOf(offset),
      offsetForPage: (target) => {
        const total = mapRef.current.text.length;
        if (total === 0 || target <= 0) return 0;
        let lo = 0;
        let hi = total - 1;
        let best = total - 1;
        while (lo <= hi) {
          const mid = (lo + hi) >> 1;
          if (pageOf(mid) >= target) {
            best = mid;
            hi = mid - 1;
          } else {
            lo = mid + 1;
          }
        }
        return best;
      },
      textLength: () => mapRef.current.text.length,
      readSelection: () => readSelection(flowRef.current, mapRef.current),
    }),
    [pageOf],
  );

  useLayoutEffect(() => {
    const flow = flowRef.current;
    if (!flow) return;
    flow.innerHTML = html;
    applyMarks(flow, marks, numbered);
    mapRef.current = buildMap(flow);
    measure();
  }, [html, marks, numbered, measure]);

  useLayoutEffect(() => {
    measure();
  }, [revision, measure]);

  useEffect(() => {
    const frame = frameRef.current;
    if (!frame || typeof ResizeObserver === "undefined") return;
    const observer = new ResizeObserver(() => measure());
    observer.observe(frame);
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
    pageRef.current = page;
    place(page, settledRef.current);
  }, [page, place]);

  return (
    <div className="reader__frame" ref={frameRef}>
      <div className="reader__flow" ref={flowRef} lang={lang ?? undefined} />
    </div>
  );
});

function readBaseline(el: Element): number {
  const raw = getComputedStyle(el).getPropertyValue("--baseline");
  const value = parseFloat(raw);
  return Number.isFinite(value) && value > 0 ? value : FALLBACK_BASELINE;
}

function buildMap(root: HTMLElement): TextMap {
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
function rectFor(map: TextMap, offset: number): DOMRect | null {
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

function readSelection(flow: HTMLElement | null, map: TextMap): Selected | null {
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
function applyMarks(root: HTMLElement, marks: Highlight[], numbered: boolean): void {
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

function markBoxes(flow: HTMLElement, width: number, gap: number, baseline: number): MarkBox[] {
  const origin = flow.getBoundingClientRect();
  const step = width + gap;
  const seen = new Set<string>();
  const boxes: MarkBox[] = [];
  flow.querySelectorAll<HTMLElement>("mark[data-mark]").forEach((element) => {
    const id = element.dataset.mark;
    if (!id || seen.has(id)) return;
    seen.add(id);
    const rect = element.getBoundingClientRect();
    boxes.push({
      id,
      page: step > 0 ? Math.max(0, Math.floor((rect.left - origin.left + 1) / step)) : 0,
      top: Math.round((rect.top - origin.top) / baseline) * baseline,
    });
  });
  return boxes;
}
