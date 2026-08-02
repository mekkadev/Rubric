/* A PDF, shown as pages rather than extracted as text.
 *
 * A scanned book has no text to reflow: it is a stack of pictures of paper, and
 * the only honest thing to do with it is to print it again. This surface draws
 * the real page — at the display's own resolution, on the stock the reader
 * chose — and keeps a selectable text layer over it where the file carries one,
 * so a mark and a lookup still work.
 *
 * MEMORY. A canvas is expensive and a scan can run to five hundred pages, so
 * only the page in view and the two beside it are ever drawn. The rest are
 * boxes of the right height and nothing else; a page that leaves that window
 * has its canvas emptied and its pdf.js page released on the spot.
 *
 * MOTION. Turning is a cut. DESIGN §7 gives the Turn to the reflowed column,
 * which slides because a line of type moves; one photograph of a page replacing
 * another is a cut, and a cut is also what makes it feel immediate. */

import {
  useCallback,
  useEffect,
  useLayoutEffect,
  useMemo,
  useRef,
  useState,
  type FormEvent,
  type KeyboardEvent as ReactKeyboardEvent,
  type RefObject,
} from "react";
import { useShell } from "../App";
import { useLang } from "../hooks/useLang";
import { api } from "../lib/ipc";
import {
  decodeBase64,
  openPdf,
  PdfLocked,
  readStock,
  type PageSize,
  type PdfFile,
  type Stock,
} from "../lib/pdf";
import { Button, Field } from "./ui";
import "../styles/pdf.css";

/** Zoom is a ratio of the fit-width scale: 1 is the page filling the column. */
const ZOOM_STEP = 1.25;
const ZOOM_MIN = 0.4;
const ZOOM_MAX = 8;

/** Trackpad travel across the page that commits a turn. */
const SWIPE = 42;
/** A pause this long ends one two-finger gesture. */
const GESTURE_END = 140;
/** Pointer travel beyond this was a drag across text, not a click. */
const DRAG_SLOP = 6;
/** The share of the width on each side that turns when clicked. */
const TURN_ZONE = 0.28;
/** A page whose top has passed this far up the frame is the one being read. */
const READING_LINE = 0.3;
/** US Letter, until the first page says otherwise. */
const LETTER: PageSize = { width: 612, height: 792 };

type Phase = "loading" | "locked" | "ready" | "missing" | "failed";

const clampZoom = (n: number) => Math.max(ZOOM_MIN, Math.min(ZOOM_MAX, Number(n.toFixed(3))));

export interface PdfPagesProps {
  bookId: string;
  /** Page to open at, counted from zero. */
  initialPage?: number;
  /** The page the reader is on, and how many there are. */
  onPage?: (page: number, pages: number) => void;
  /** Text the reader has selected on the page, for a mark or a lookup. */
  onSelect?: (text: string, page: number) => void;
  /** The line of controls at the foot. On unless the page around this one
   * already carries them: a page cannot be turned by a shortcut nobody can
   * see. */
  controls?: boolean;
}

export function PdfPages({
  bookId,
  initialPage = 0,
  onPage,
  onSelect,
  controls = true,
}: PdfPagesProps) {
  const { settings } = useShell();
  const words = useLang();
  const { t } = words;
  const [phase, setPhase] = useState<Phase>("loading");
  const [file, setFile] = useState<PdfFile | null>(null);
  const [refused, setRefused] = useState(false);
  const [password, setPassword] = useState("");
  const [index, setIndex] = useState(Math.max(0, initialPage));
  const [zoom, setZoom] = useState(1);
  const [sizes, setSizes] = useState<ReadonlyMap<number, PageSize>>(() => new Map());
  const [frame, setFrame] = useState({ width: 0, height: 0 });
  const [stock, setStock] = useState<Stock>(readStock);
  const [typed, setTyped] = useState("1");

  const rootRef = useRef<HTMLDivElement | null>(null);
  const frameRef = useRef<HTMLDivElement | null>(null);
  const bytesRef = useRef<Uint8Array | null>(null);
  const indexRef = useRef(index);
  /** Where in the current page the reader was, as a fraction of its height, so
   * a change of zoom or a corrected page size puts them back. */
  const withinRef = useRef(0);
  const focusedRef = useRef(false);

  const scroll = settings.flow === "scroll";
  const pages = file?.pages ?? 0;

  /* ---- The file ---------------------------------------------------------- */

  useEffect(() => {
    let live = true;
    setPhase("loading");
    setFile(null);
    setRefused(false);
    setPassword("");
    setSizes(new Map());
    bytesRef.current = null;

    void (async () => {
      try {
        const engine = await api();
        const raw = await engine.document(bookId);
        if (!live) return;
        if (!raw) {
          setPhase("missing");
          return;
        }
        const bytes = decodeBase64(raw.base64);
        bytesRef.current = bytes;
        const opened = await openPdf(bytes);
        if (!live) {
          opened.close();
          return;
        }
        setFile(opened);
        setPhase("ready");
      } catch (error) {
        if (!live) return;
        if (error instanceof PdfLocked) {
          setRefused(error.wrong);
          setPhase("locked");
          return;
        }
        setPhase("failed");
      }
    })();

    return () => {
      live = false;
    };
  }, [bookId]);

  // The worker and every page it holds go with the file.
  useEffect(() => () => file?.close(), [file]);

  const unlock = useCallback(
    (event: FormEvent) => {
      event.preventDefault();
      const bytes = bytesRef.current;
      if (!bytes || !password) return;
      setPhase("loading");
      void (async () => {
        try {
          const opened = await openPdf(bytes, password);
          setFile(opened);
          setPhase("ready");
        } catch (error) {
          if (error instanceof PdfLocked) {
            setRefused(true);
            setPhase("locked");
            return;
          }
          setPhase("failed");
        }
      })();
    },
    [password],
  );

  /* ---- Stock, frame, geometry -------------------------------------------- */

  // The stock is on the document element, and `auto` changes it without anyone
  // touching the settings.
  useEffect(() => {
    const apply = () => setStock(readStock());
    apply();
    const observer = new MutationObserver(apply);
    observer.observe(document.documentElement, {
      attributes: true,
      attributeFilter: ["data-stock"],
    });
    return () => observer.disconnect();
  }, []);

  useEffect(() => {
    const box = frameRef.current;
    if (!box || typeof ResizeObserver === "undefined") return;
    const measure = () => setFrame({ width: box.clientWidth, height: box.clientHeight });
    const observer = new ResizeObserver(measure);
    observer.observe(box);
    measure();
    return () => observer.disconnect();
  }, [phase]);

  const onSize = useCallback((at: number, size: PageSize) => {
    setSizes((known) => {
      const had = known.get(at);
      if (had && had.width === size.width && had.height === size.height) return known;
      const next = new Map(known);
      next.set(at, size);
      return next;
    });
  }, []);

  useEffect(() => {
    if (!file) return;
    let live = true;
    void file
      .size(0)
      .then((size) => live && onSize(0, size))
      .catch(() => undefined);
  }, [file, onSize]);

  const baseline = useBaseline(rootRef);
  const gap = baseline * 2;

  const first = sizes.get(0) ?? LETTER;
  const sizeOf = useCallback(
    (at: number) => sizes.get(at) ?? sizes.get(0) ?? LETTER,
    [sizes],
  );

  // Every page is set at one scale, taken from the first page, so a file with
  // one odd leaf in it does not change size as the reader passes it.
  const column = Math.max(1, frame.width - gap * 2);
  const scale = Math.max(0.02, (column / first.width) * zoom);

  const geometry = useMemo(() => {
    const tops: number[] = [];
    let y = 0;
    for (let at = 0; at < pages; at++) {
      tops.push(y);
      y += Math.round(sizeOf(at).height * scale) + gap;
    }
    return { tops, height: Math.max(0, y - gap) };
  }, [pages, scale, gap, sizeOf]);

  const topOf = useCallback((at: number) => geometry.tops[at] ?? 0, [geometry]);

  /* ---- Where the reader is ----------------------------------------------- */

  const goTo = useCallback(
    (at: number) => {
      const target = Math.max(0, Math.min(at, Math.max(0, pages - 1)));
      withinRef.current = 0;
      indexRef.current = target;
      setIndex(target);
      const box = frameRef.current;
      if (box && scroll) box.scrollTop = topOf(target);
      if (box && !scroll) box.scrollTop = 0;
    },
    [pages, scroll, topOf],
  );

  const turn = useCallback((delta: number) => goTo(indexRef.current + delta), [goTo]);

  useEffect(() => {
    indexRef.current = index;
    setTyped(`${index + 1}`);
    if (pages > 0) onPage?.(index, pages);
  }, [index, pages, onPage]);

  // Open where the reader left off. This runs on the arrival of a file and on
  // nothing else — `initialPage` is where the book was left, not where it is.
  const arriveAt = useRef(initialPage);
  arriveAt.current = initialPage;
  const arrivedIn = useRef<PdfFile | null>(null);
  useEffect(() => {
    if (!file || arrivedIn.current === file) return;
    arrivedIn.current = file;
    focusedRef.current = false;
    goTo(Math.min(Math.max(0, arriveAt.current), file.pages - 1));
  }, [file, goTo]);

  // A page measured or a zoom changed moves everything below it; put the reader
  // back on the same part of the same page.
  useLayoutEffect(() => {
    const box = frameRef.current;
    if (!box || !scroll || pages === 0) return;
    const height = Math.round(sizeOf(indexRef.current).height * scale);
    box.scrollTop = topOf(indexRef.current) + withinRef.current * height;
  }, [scale, geometry, scroll, pages, sizeOf, topOf]);

  useEffect(() => {
    const box = frameRef.current;
    if (!box || !scroll) return;
    let waiting = 0;
    const settle = () => {
      waiting = 0;
      const line = box.scrollTop + box.clientHeight * READING_LINE;
      let at = 0;
      while (at + 1 < pages && topOf(at + 1) <= line) at++;
      const height = Math.max(1, Math.round(sizeOf(at).height * scale));
      withinRef.current = Math.max(0, Math.min(1, (box.scrollTop - topOf(at)) / height));
      if (at !== indexRef.current) {
        indexRef.current = at;
        setIndex(at);
      }
    };
    const onScroll = () => {
      if (waiting) return;
      waiting = requestAnimationFrame(settle);
    };
    box.addEventListener("scroll", onScroll, { passive: true });
    return () => {
      box.removeEventListener("scroll", onScroll);
      if (waiting) cancelAnimationFrame(waiting);
    };
  }, [scroll, pages, scale, sizeOf, topOf]);

  /* ---- Zoom -------------------------------------------------------------- */

  const setZoomAt = useCallback((next: number) => setZoom(clampZoom(next)), []);

  /* ---- Hands ------------------------------------------------------------- */

  // Pinch on a trackpad arrives as a wheel event with `ctrlKey` set; a
  // two-finger swipe across a paged file turns it, and a wheel notch on a page
  // taller than the frame scrolls until the page runs out and then turns.
  useEffect(() => {
    const box = frameRef.current;
    if (!box || phase !== "ready") return;
    let travel = 0;
    let armed = true;
    let idle = 0;

    const rest = () => {
      window.clearTimeout(idle);
      idle = window.setTimeout(() => {
        travel = 0;
        armed = true;
      }, GESTURE_END);
    };

    const onWheel = (event: WheelEvent) => {
      if (event.ctrlKey || event.metaKey) {
        // A pinch on the trackpad. Exponential so that the same travel is the
        // same proportion at every zoom, and never a negative factor.
        event.preventDefault();
        setZoom((held) => clampZoom(held * Math.exp(-event.deltaY / 200)));
        return;
      }
      if (scroll) return;

      const across = Math.abs(event.deltaX) > Math.abs(event.deltaY);
      const delta = across ? event.deltaX : event.deltaY;
      if (delta === 0) return;
      if (!across) {
        // Let the page itself scroll while it still has somewhere to go.
        const room = box.scrollHeight - box.clientHeight;
        const at = delta > 0 ? box.scrollTop >= room - 1 : box.scrollTop <= 0;
        if (!at) return;
      }
      event.preventDefault();
      travel += delta;
      rest();
      if (!armed || Math.abs(travel) < SWIPE) return;
      armed = false;
      travel = 0;
      turn(delta > 0 ? 1 : -1);
    };

    box.addEventListener("wheel", onWheel, { passive: false });
    return () => {
      box.removeEventListener("wheel", onWheel);
      window.clearTimeout(idle);
    };
  }, [phase, scroll, turn]);

  // The outer thirds turn, as they do in the reflowed page — unless the click
  // was the end of a drag across text, which is a selection.
  useEffect(() => {
    const box = frameRef.current;
    if (!box || phase !== "ready") return;
    let from: { x: number; y: number } | null = null;

    const onDown = (event: PointerEvent) => {
      from = event.button === 0 ? { x: event.clientX, y: event.clientY } : null;
    };

    const onUp = (event: PointerEvent) => {
      const start = from;
      from = null;
      const chosen = window.getSelection()?.toString().trim() ?? "";
      if (chosen) {
        onSelect?.(chosen, indexRef.current);
        return;
      }
      if (!settings.clickToTurn || !start || event.button !== 0) return;
      if (Math.hypot(event.clientX - start.x, event.clientY - start.y) > DRAG_SLOP) return;
      if (event.target instanceof Element && event.target.closest("button, input")) return;
      const box2 = box.getBoundingClientRect();
      const across = (event.clientX - box2.left) / Math.max(1, box2.width);
      if (across > 1 - TURN_ZONE) turn(1);
      else if (across < TURN_ZONE) turn(-1);
    };

    box.addEventListener("pointerdown", onDown);
    box.addEventListener("pointerup", onUp);
    return () => {
      box.removeEventListener("pointerdown", onDown);
      box.removeEventListener("pointerup", onUp);
    };
  }, [phase, settings.clickToTurn, turn, onSelect]);

  // The keys are the book's, and they belong to this surface rather than to the
  // window, so nothing else on the page answers them twice. Up and down are
  // left alone: on a page taller than the frame they scroll it.
  const onKeyDown = (event: ReactKeyboardEvent<HTMLDivElement>) => {
    const target = event.target;
    if (target instanceof HTMLInputElement) return;
    // A button under the hand answers its own space bar.
    if (target instanceof HTMLButtonElement && (event.key === " " || event.key === "Enter")) return;
    switch (event.key) {
      case "ArrowRight":
      case "PageDown":
        turn(1);
        break;
      case "ArrowLeft":
      case "PageUp":
        turn(-1);
        break;
      case " ":
        turn(event.shiftKey ? -1 : 1);
        break;
      case "Home":
        goTo(0);
        break;
      case "End":
        goTo(pages - 1);
        break;
      case "+":
      case "=":
        setZoomAt(zoom * ZOOM_STEP);
        break;
      case "-":
        setZoomAt(zoom / ZOOM_STEP);
        break;
      case "0":
        setZoom(1);
        break;
      default:
        return;
    }
    event.preventDefault();
  };

  // Reading is what this surface is for, so it takes the keys as soon as the
  // file is open rather than waiting to be clicked.
  useEffect(() => {
    if (phase === "ready" && !focusedRef.current) {
      focusedRef.current = true;
      rootRef.current?.focus({ preventScroll: true });
    }
  }, [phase]);

  /* ---- The page ---------------------------------------------------------- */

  const shown: number[] = [];
  for (let at = index - 1; at <= index + 1; at++) {
    if (at >= 0 && at < pages) shown.push(at);
  }

  const jump = (event: ReactKeyboardEvent<HTMLInputElement>) => {
    if (event.key !== "Enter") return;
    const wanted = Number.parseInt(typed, 10);
    if (Number.isFinite(wanted)) goTo(wanted - 1);
    else setTyped(`${index + 1}`);
    event.preventDefault();
  };

  return (
    <div
      className="pdf"
      ref={rootRef}
      data-flow={scroll ? "scroll" : "page"}
      tabIndex={-1}
      onKeyDown={onKeyDown}
    >
      <div className="pdf__frame" ref={frameRef}>
        {phase === "loading" && <p className="pdf__notice">{t("pdf.opening")}</p>}
        {phase === "missing" && <p className="pdf__notice">{t("book.noStoredFile")}</p>}
        {phase === "failed" && <p className="pdf__notice">{t("pdf.failed")}</p>}

        {phase === "locked" && (
          <form className="pdf__locked" onSubmit={unlock}>
            <Field
              className="pdf__password"
              label={t("pdf.password")}
              type="password"
              hint={t("pdf.locked")}
              error={refused ? t("pdf.wrongPassword") : undefined}
              value={password}
              autoFocus
              onChange={(event) => setPassword(event.target.value)}
            />
            <Button tone="primary" type="submit">
              {t("pdf.unlock")}
            </Button>
          </form>
        )}

        {/* Nothing is drawn until the frame has been measured: the scale comes
          * from its width, and a page drawn at the wrong one is a page drawn
          * twice. */}
        {phase === "ready" && file && frame.width > 0 && (
          <div
            className="pdf__stack"
            style={
              scroll
                ? { height: `${geometry.height}px`, width: `${Math.round(first.width * scale)}px` }
                : {
                    height: `${Math.round(sizeOf(index).height * scale)}px`,
                    width: `${Math.round(sizeOf(index).width * scale)}px`,
                  }
            }
          >
            {shown.map((at) => (
              <Sheet
                key={at}
                file={file}
                index={at}
                scale={scale}
                ground={stock.ground}
                dark={stock.dark}
                size={sizeOf(at)}
                top={scroll ? topOf(at) : 0}
                shown={scroll || at === index}
                torn={t("pdf.pageFailed", { page: at + 1 })}
                onSize={onSize}
              />
            ))}
          </div>
        )}
      </div>

      {controls && (
        <div className="pdf__bar">
          <span className="pdf__group">
            <Button
              tone="quiet"
              onClick={() => turn(-1)}
              disabled={phase !== "ready" || index <= 0}
            >
              {t("action.previousPage")}
            </Button>
            <Button
              tone="quiet"
              onClick={() => turn(1)}
              disabled={phase !== "ready" || index >= pages - 1}
            >
              {t("action.nextPage")}
            </Button>
          </span>

          {/* The one place in the product where a sentence is set around a
            * field, so its two halves are two keys rather than one. */}
          <span className="pdf__place">
            {t("page.before")}{" "}
            <input
              className="ui-field__input pdf__number tnum"
              value={typed}
              inputMode="numeric"
              aria-label={t("page.number")}
              disabled={phase !== "ready"}
              onChange={(event) => setTyped(event.target.value.replace(/[^\d]/g, ""))}
              onKeyDown={jump}
              onBlur={() => setTyped(`${index + 1}`)}
            />{" "}
            <span className="tnum">
              {t("page.after", { pages: pages ? words.number(pages) : "—" })}
            </span>
          </span>

          {/* Not a Stepper: the zoom doubles rather than counts, so a step of
            * it is not a fixed figure and the value between the two controls is
            * a report and not a number to drag. */}
          <span className="pdf__group">
            <Button
              tone="quiet"
              onClick={() => setZoomAt(zoom / ZOOM_STEP)}
              disabled={zoom <= ZOOM_MIN}
            >
              {t("action.smaller")}
            </Button>
            <span className="pdf__zoom tnum">{words.percent(zoom)}</span>
            <Button
              tone="quiet"
              onClick={() => setZoomAt(zoom * ZOOM_STEP)}
              disabled={zoom >= ZOOM_MAX}
            >
              {t("action.larger")}
            </Button>
            <Button tone="quiet" onClick={() => setZoom(1)} disabled={zoom === 1}>
              {t("pdf.fitWidth")}
            </Button>
          </span>
        </div>
      )}
    </div>
  );
}

/* ---- One page ----------------------------------------------------------- */

interface SheetProps {
  file: PdfFile;
  index: number;
  scale: number;
  ground: string;
  dark: boolean;
  size: PageSize;
  top: number;
  shown: boolean;
  /** What is set where the page will not draw. Handed down already written:
   * one sheet of a five-hundred-page scan has no business holding the hook. */
  torn: string;
  onSize: (index: number, size: PageSize) => void;
}

function Sheet({ file, index, scale, ground, dark, size, top, shown, torn, onSize }: SheetProps) {
  const canvasRef = useRef<HTMLCanvasElement | null>(null);
  const textRef = useRef<HTMLDivElement | null>(null);
  const [failed, setFailed] = useState(false);

  useEffect(() => {
    let live = true;
    void file
      .size(index)
      .then((measured) => live && onSize(index, measured))
      .catch(() => undefined);
    return () => {
      live = false;
    };
  }, [file, index, onSize]);

  useEffect(() => {
    const canvas = canvasRef.current;
    if (!canvas) return;
    let live = true;
    setFailed(false);
    const drawing = file.draw(index, { canvas, text: textRef.current, scale, ground });
    void drawing.done.catch(() => live && setFailed(true));
    return () => {
      live = false;
      drawing.cancel();
      // Emptied here rather than left to the collector: the whole point of the
      // three-page window is that a long file holds three canvases, and a
      // canvas the collector has not reached yet is still megabytes of memory.
      canvas.width = 0;
      canvas.height = 0;
      textRef.current?.replaceChildren();
      file.release(index);
    };
  }, [file, index, scale, ground]);

  const width = Math.round(size.width * scale);
  const height = Math.round(size.height * scale);

  return (
    <div
      className="pdf__sheet"
      data-shown={shown ? "true" : "false"}
      style={{ top: `${top}px`, width: `${width}px`, height: `${height}px` }}
    >
      <canvas className="pdf__canvas" ref={canvasRef} data-invert={dark ? "true" : "false"} />
      <div className="pdf__text" ref={textRef} />
      {failed && <p className="pdf__torn">{torn}</p>}
    </div>
  );
}

/** The baseline in pixels. It is a token, but the geometry of a fixed page has
 * to be arithmetic, so it is read rather than written. */
function useBaseline(ref: RefObject<HTMLElement | null>): number {
  const [baseline, setBaseline] = useState(15.5);
  useLayoutEffect(() => {
    const element = ref.current ?? document.documentElement;
    const read = parseFloat(getComputedStyle(element).getPropertyValue("--baseline"));
    if (Number.isFinite(read) && read > 0) {
      setBaseline((held) => (Math.abs(held - read) < 0.01 ? held : read));
    }
  });
  return baseline;
}
