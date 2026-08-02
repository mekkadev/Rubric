/* A comic, shown one page at a time.
 *
 * The engine keeps a CBZ whole — it is a zip of pictures and there is nothing
 * in it to reflow — and hands it over as bytes. So the archive is opened here:
 * the central directory is read straight out of the buffer and each page is
 * inflated with DecompressionStream, which is in WKWebView. No zip library
 * enters the bundle for a format that is a directory table and a deflate
 * stream.
 *
 * MEMORY. A comic runs to two hundred pages of several megabytes each, so only
 * a window of them is ever unpacked: the page in view, the two after it, and
 * the one behind. Everything else has its blob URL revoked on the spot, which
 * is what actually returns the memory — a blob URL is a reference, and the
 * collector will not take the bytes while one is outstanding.
 *
 * MOTION. Turning is a cut. DESIGN §7 gives the Turn to the reflowed column,
 * which slides because a line of type moves; one drawing replacing another is
 * a cut, and a cut is what makes it feel immediate.
 *
 * The artwork is never touched: no tint, no inversion, no filter. It sits on
 * whatever stock the reader chose, which is the only thing on this surface the
 * settings reach. */

import {
  useCallback,
  useEffect,
  useRef,
  useState,
  type KeyboardEvent as ReactKeyboardEvent,
  type SyntheticEvent,
} from "react";
import { useShell } from "../App";
import { useLang, type Words } from "../hooks/useLang";
import { api } from "../lib/ipc";
import { Button, Toggle } from "./ui";
import "../styles/images.css";

/** Pages kept unpacked ahead of the one in view, and behind it. */
const AHEAD = 2;
const BEHIND = 1;
/** Trackpad travel across the page that commits a turn. */
const SWIPE = 42;
/** A pause this long ends one two-finger gesture. */
const GESTURE_END = 140;
/** A vertical delta at least this large is a mouse wheel, not a trackpad. */
const NOTCH = 40;
/** One notch, one page: a wheel cannot turn again until this has passed. */
const NOTCH_REST = 90;
/** Pointer travel beyond this was a drag, not a click. */
const DRAG_SLOP = 6;
/** The share of the width on each side that turns when clicked. */
const TURN_ZONE = 0.28;
/** Position goes to the engine no more often than this. */
const PROGRESS_INTERVAL = 2_000;

type Phase = "loading" | "ready" | "empty" | "missing" | "failed";

export interface ImagePagesProps {
  bookId: string;
  /** Page to open at, counted from zero. Defaults to where the book was left. */
  initialPage?: number;
  /** Running head. Defaults to the title the engine holds. */
  title?: string;
  /** The page the reader is on, and how many there are. */
  onPage?: (page: number, pages: number) => void;
  /** The line of controls at the foot. On unless whatever surrounds this
   * already carries them: a page cannot be turned by a shortcut nobody can
   * see. */
  controls?: boolean;
  /** Running head and folio. Off if the surrounding page draws its own. */
  furniture?: boolean;
  /** Record the page reached, so the index shows how far in the reader is.
   * Off if the surrounding page is already saving it. */
  saveProgress?: boolean;
}

export function ImagePages({
  bookId,
  initialPage,
  title,
  onPage,
  controls = true,
  furniture = true,
  saveProgress = true,
}: ImagePagesProps) {
  const { settings } = useShell();
  const words = useLang();
  const { t } = words;
  const [phase, setPhase] = useState<Phase>("loading");
  const [entries, setEntries] = useState<readonly PageEntry[]>([]);
  const [sheets, setSheets] = useState<ReadonlyMap<number, string>>(() => new Map());
  const [index, setIndex] = useState(0);
  const [shape, setShape] = useState<{ width: number; height: number } | null>(null);
  const [frame, setFrame] = useState({ width: 0, height: 0 });
  const [chosenSpread, setChosenSpread] = useState<boolean | null>(null);
  const [storedTitle, setStoredTitle] = useState("");
  /** Whether the reader has been put where they left off. Until they have,
   * nothing is recorded: page one would otherwise be written over the page
   * they were actually on. */
  const [placed, setPlaced] = useState(false);
  const [typed, setTyped] = useState("1");

  const rootRef = useRef<HTMLDivElement | null>(null);
  const frameRef = useRef<HTMLDivElement | null>(null);
  const bytesRef = useRef<Uint8Array | null>(null);
  /** Unpacked pages, by index. The map is the owner of every blob URL in it. */
  const heldRef = useRef(new Map<number, string>());
  /** Pages that would not unpack. Held so they are not attempted every turn. */
  const brokenRef = useRef(new Set<number>());
  const indexRef = useRef(0);
  const focusedRef = useRef(false);
  const savedAt = useRef(0);

  const count = entries.length;

  /* ---- The archive ------------------------------------------------------- */

  useEffect(() => {
    let live = true;
    setPhase("loading");
    setEntries([]);
    setShape(null);
    setChosenSpread(null);
    releaseAll(heldRef.current);
    brokenRef.current.clear();
    setSheets(new Map());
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
        const found = readArchive(bytes);
        if (!live) return;
        bytesRef.current = bytes;
        setEntries(found);
        setPhase(found.length === 0 ? "empty" : "ready");
      } catch {
        // A comic that will not open is a damaged file, which is ordinary.
        if (live) setPhase("failed");
      }
    })();

    return () => {
      live = false;
    };
  }, [bookId]);

  // Where the book was left is read once, on opening it; it is not a control
  // the surrounding page drives afterwards, so it is held in a ref rather than
  // put in the dependencies where it would restart the book mid-read.
  const wantedRef = useRef(initialPage);
  wantedRef.current = initialPage;

  // The title for the running head, and the page the book was left on. Both
  // come from the manifest unless the surrounding page has already passed them.
  useEffect(() => {
    let live = true;
    setPlaced(false);
    void api()
      .then((engine) => engine.openBook(bookId))
      .then((manifest) => {
        if (!live) return;
        setStoredTitle(manifest.meta.title);
        const at = Math.max(0, wantedRef.current ?? manifest.progress?.chapter ?? 0);
        indexRef.current = at;
        setIndex(at);
        setPlaced(true);
      })
      // A manifest that will not load costs the reader their place, not their
      // comic: the archive still opens, at page one.
      .catch(() => {
        if (live) setPlaced(true);
      });
    return () => {
      live = false;
    };
  }, [bookId]);

  useEffect(() => {
    const map = heldRef.current;
    return () => releaseAll(map);
  }, []);

  /* ---- What is shown ----------------------------------------------------- */

  useEffect(() => {
    const box = frameRef.current;
    if (!box || typeof ResizeObserver === "undefined") return;
    const measure = () => setFrame({ width: box.clientWidth, height: box.clientHeight });
    const observer = new ResizeObserver(measure);
    observer.observe(box);
    measure();
    return () => observer.disconnect();
  }, [phase]);

  // Comics are drawn as spreads, so a window wider than it is tall shows two
  // portrait pages side by side. The reader may say otherwise; that choice is
  // kept until the book is closed.
  const wideWindow = frame.width > frame.height;
  const portrait = shape !== null && shape.height > shape.width;
  const spread = (chosenSpread ?? (wideWindow && portrait)) && count > 1;

  // A codex opens on a recto: the cover stands alone, and every pair after it
  // is verso and recto. A wide splash page is set in its half rather than
  // breaking that parity, which would put the reader on the wrong side of
  // every spread that followed.
  const left = spread ? (index === 0 ? 0 : index - ((index + 1) % 2)) : index;
  const span = spread && left > 0 && left + 1 < count ? 2 : 1;

  const goTo = useCallback(
    (at: number) => {
      const last = Math.max(0, count - 1);
      const target = Math.max(0, Math.min(at, last));
      indexRef.current = target;
      setIndex(target);
    },
    [count],
  );

  const turn = useCallback(
    (delta: number) => {
      if (delta > 0) goTo(left + span);
      else goTo(left - 1);
    },
    [goTo, left, span],
  );

  // The remembered page can be past the end of an archive that has since lost
  // members, and it arrives before the archive has been read at all.
  useEffect(() => {
    if (count > 0 && indexRef.current > count - 1) goTo(count - 1);
  }, [count, goTo]);

  useEffect(() => {
    setTyped(`${left + 1}`);
    if (count > 0) onPage?.(left, count);
  }, [left, count, onPage]);

  // Position is a page number, and it goes to the engine the way the reflowed
  // reader's does. A comic's pages are its chapters, so the page is the
  // chapter; the percentage counts the page in view as read, which is what
  // makes the last page read as finished.
  useEffect(() => {
    if (!saveProgress || !placed || count === 0) return;
    const wait = Math.max(0, PROGRESS_INTERVAL - (Date.now() - savedAt.current));
    const timer = window.setTimeout(() => {
      savedAt.current = Date.now();
      void api()
        .then((engine) =>
          engine.setProgress(bookId, {
            chapter: left,
            offset: 0,
            percent: Math.min(1, (left + span) / count),
            updated_at: Math.round(Date.now() / 1000),
          }),
        )
        .catch(() => undefined);
    }, wait);
    return () => window.clearTimeout(timer);
  }, [bookId, left, span, count, saveProgress, placed]);

  /* ---- Unpacking --------------------------------------------------------- */

  useEffect(() => {
    const bytes = bytesRef.current;
    const held = heldRef.current;
    if (!bytes || count === 0) return;
    let live = true;

    // Nearest first: the page in view before the one being read towards.
    const order: number[] = [];
    for (let at = left; at < left + span; at++) order.push(at);
    for (let at = 1; at <= AHEAD; at++) order.push(left + span - 1 + at);
    for (let at = 1; at <= BEHIND; at++) order.push(left - at);
    const wanted = order.filter((at) => at >= 0 && at < count);
    const keep = new Set(wanted);

    let released = false;
    for (const at of [...held.keys()]) {
      if (keep.has(at)) continue;
      const url = held.get(at);
      if (url) URL.revokeObjectURL(url);
      held.delete(at);
      released = true;
    }
    if (released) setSheets(new Map(held));

    void (async () => {
      for (const at of wanted) {
        if (!live) return;
        if (held.has(at) || brokenRef.current.has(at)) continue;
        const entry = entries[at];
        if (!entry) continue;
        try {
          const blob = await readPage(bytes, entry);
          if (!live) return;
          held.set(at, URL.createObjectURL(blob));
        } catch {
          brokenRef.current.add(at);
        }
        setSheets(new Map(held));
      }
    })();

    return () => {
      live = false;
    };
  }, [entries, count, left, span]);

  /* ---- Hands ------------------------------------------------------------- */

  // A fitted page has nowhere to scroll, so every wheel and every swipe is a
  // turn. A wheel notch is one page; a trackpad sends a stream of small deltas
  // and has to travel a distance before it commits, or one flick pages through
  // half the book.
  useEffect(() => {
    const box = frameRef.current;
    if (!box || phase !== "ready") return;
    let travel = 0;
    let armed = true;
    let idle = 0;

    const onWheel = (event: WheelEvent) => {
      const across = Math.abs(event.deltaX) > Math.abs(event.deltaY);
      const delta = across ? event.deltaX : event.deltaY;
      if (delta === 0) return;
      event.preventDefault();

      if (!across && (event.deltaMode !== 0 || Math.abs(delta) >= NOTCH)) {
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

    box.addEventListener("wheel", onWheel, { passive: false });
    return () => {
      box.removeEventListener("wheel", onWheel);
      window.clearTimeout(idle);
    };
  }, [phase, turn]);

  // The outer thirds turn, as they do on the reflowed page.
  useEffect(() => {
    const box = frameRef.current;
    if (!box || phase !== "ready" || !settings.clickToTurn) return;
    let from: { x: number; y: number } | null = null;

    const onDown = (event: PointerEvent) => {
      from = event.button === 0 ? { x: event.clientX, y: event.clientY } : null;
    };

    const onUp = (event: PointerEvent) => {
      const start = from;
      from = null;
      if (!start || event.button !== 0) return;
      if (Math.hypot(event.clientX - start.x, event.clientY - start.y) > DRAG_SLOP) return;
      const rect = box.getBoundingClientRect();
      const across = (event.clientX - rect.left) / Math.max(1, rect.width);
      if (across > 1 - TURN_ZONE) turn(1);
      else if (across < TURN_ZONE) turn(-1);
    };

    box.addEventListener("pointerdown", onDown);
    box.addEventListener("pointerup", onUp);
    return () => {
      box.removeEventListener("pointerdown", onDown);
      box.removeEventListener("pointerup", onUp);
    };
  }, [phase, settings.clickToTurn, turn]);

  // The keys belong to this surface rather than to the window, so nothing else
  // on the page answers them twice. Up and down turn as well: unlike a scan of
  // a book page, a fitted comic page never has more of itself below the fold.
  const onKeyDown = (event: ReactKeyboardEvent<HTMLDivElement>) => {
    const target = event.target;
    if (target instanceof HTMLInputElement) return;
    if (target instanceof HTMLButtonElement && (event.key === " " || event.key === "Enter")) return;
    switch (event.key) {
      case "ArrowRight":
      case "ArrowDown":
      case "PageDown":
        turn(1);
        break;
      case "ArrowLeft":
      case "ArrowUp":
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
        goTo(count - 1);
        break;
      default:
        return;
    }
    event.preventDefault();
  };

  useEffect(() => {
    if (phase === "ready" && !focusedRef.current) {
      focusedRef.current = true;
      rootRef.current?.focus({ preventScroll: true });
    }
  }, [phase]);

  /* ---- The page ---------------------------------------------------------- */

  const onMeasure = (event: SyntheticEvent<HTMLImageElement>) => {
    const image = event.currentTarget;
    if (image.naturalWidth <= 0 || image.naturalHeight <= 0) return;
    // The first page measured decides the shape of the book. A comic is drawn
    // at one trim size; the odd landscape splash inside it is not the format.
    setShape((known) => known ?? { width: image.naturalWidth, height: image.naturalHeight });
  };

  const jump = (event: ReactKeyboardEvent<HTMLInputElement>) => {
    if (event.key !== "Enter") return;
    const wanted = Number.parseInt(typed, 10);
    if (Number.isFinite(wanted)) goTo(wanted - 1);
    else setTyped(`${left + 1}`);
    event.preventDefault();
  };

  const shown: number[] = [];
  for (let at = left; at < left + span && at < count; at++) shown.push(at);
  const remaining = Math.max(0, count - (left + span));

  return (
    <div className="comic" ref={rootRef} tabIndex={-1} onKeyDown={onKeyDown}>
      {furniture && (
        <header className="comic__head furniture">
          <span className="comic__title">{title ?? storedTitle}</span>
        </header>
      )}

      <div className="comic__frame" ref={frameRef}>
        {phase === "loading" && <p className="comic__notice">{t("comic.opening")}</p>}
        {phase === "missing" && <p className="comic__notice">{t("book.noStoredFile")}</p>}
        {phase === "failed" && <p className="comic__notice">{t("comic.failed")}</p>}
        {phase === "empty" && <p className="comic__notice">{t("comic.empty")}</p>}

        {phase === "ready" &&
          shown.map((at, side) => {
            const url = sheets.get(at);
            const where = span > 1 ? (side === 0 ? "left" : "right") : "alone";
            return url ? (
              <img
                className="comic__page"
                key={at}
                data-side={where}
                src={url}
                alt={t("comic.pageAlt", { page: at + 1 })}
                draggable={false}
                onLoad={onMeasure}
              />
            ) : (
              <p className="comic__notice" key={at}>
                {brokenRef.current.has(at)
                  ? t("comic.pageFailed", { page: at + 1 })
                  : t("comic.unpacking", { page: at + 1 })}
              </p>
            );
          })}
      </div>

      {furniture && (
        <footer className="comic__folio">
          <span>{pagesLeft(words, remaining, span)}</span>
          <span className="comic__place">
            <span className="comic__rule" aria-hidden="true" />
            <span className="tnum">
              {span > 1
                ? `${words.number(left + 1)}–${words.number(left + span)}`
                : words.number(left + 1)}
            </span>
          </span>
        </footer>
      )}

      {controls && (
        <div className="comic__bar">
          <span className="comic__group">
            <Button
              tone="quiet"
              onClick={() => turn(-1)}
              disabled={phase !== "ready" || left <= 0}
            >
              {t("action.previousPage")}
            </Button>
            <Button
              tone="quiet"
              onClick={() => turn(1)}
              disabled={phase !== "ready" || left + span >= count}
            >
              {t("action.nextPage")}
            </Button>
          </span>

          {/* The two halves of one line, because the field stands between
            * them. Nothing else in the product is set this way. */}
          <span className="comic__of">
            {t("page.before")}{" "}
            <input
              className="ui-field__input comic__number tnum"
              value={typed}
              inputMode="numeric"
              aria-label={t("page.number")}
              disabled={phase !== "ready"}
              onChange={(event) => setTyped(event.target.value.replace(/[^\d]/g, ""))}
              onKeyDown={jump}
              onBlur={() => setTyped(`${left + 1}`)}
            />{" "}
            <span className="tnum">
              {t("page.after", { pages: count ? words.number(count) : "—" })}
            </span>
          </span>

          {/* The same setting as the reading page's spread, and it says the
            * same two words, so a reader who has met one has met both. */}
          <span className="comic__group">
            <Toggle
              label={t("settings.spread")}
              words={[t("settings.spread.one"), t("settings.spread.two")]}
              checked={spread}
              disabled={phase !== "ready" || count < 2}
              onChange={setChosenSpread}
            />
          </span>
        </div>
      )}
    </div>
  );
}

/** What the folio says is left, in pages rather than in minutes: nobody reads a
 * comic at a rate you can put a number on. */
function pagesLeft(w: Words, remaining: number, span: number): string {
  if (remaining === 0) return w.t(span > 1 ? "comic.lastPages" : "comic.lastPage");
  return w.t("comic.pagesLeft", { count: remaining });
}

function releaseAll(held: Map<number, string>): void {
  for (const url of held.values()) URL.revokeObjectURL(url);
  held.clear();
}

/* ---- The archive --------------------------------------------------------- */

/* A zip is read from its end: the last record points at the central directory,
 * the directory names every member and where it starts, and each member starts
 * with a header of its own whose length has to be read before the bytes begin.
 * Nothing here trusts a length it has not checked — a damaged comic is an
 * ordinary thing to be handed. */

const SIG_END = 0x06054b50;
const SIG_END64 = 0x06064b50;
const SIG_LOCATOR64 = 0x07064b50;
const SIG_CENTRAL = 0x02014b50;
const SIG_LOCAL = 0x04034b50;
/** A 32-bit field holding this means the real value is in the zip64 extra. */
const WIDE = 0xffffffff;
/** Longest comment a zip may carry, and so how far back the end record can be. */
const MAX_COMMENT = 0xffff;
/** Deflate, and stored. Every other method belongs to a compressor no reader
 * of comics has met. */
const DEFLATED = 8;
const STORED = 0;

interface PageEntry {
  name: string;
  mime: string;
  /** Where the member's own local header begins. */
  header: number;
  compressed: number;
  method: number;
  encrypted: boolean;
}

/** Extensions a comic page arrives as. Mirrors core/src/formats/cbz.rs; the two
 * lists have to agree, or the interface shows a different page count than the
 * engine parsed. */
const IMAGE_TYPES: readonly (readonly [string, string])[] = [
  ["jpg", "image/jpeg"],
  ["jpeg", "image/jpeg"],
  ["jpe", "image/jpeg"],
  ["png", "image/png"],
  ["gif", "image/gif"],
  ["webp", "image/webp"],
  ["bmp", "image/bmp"],
  ["avif", "image/avif"],
  ["jxl", "image/jxl"],
  ["tif", "image/tiff"],
  ["tiff", "image/tiff"],
];

/** What a desktop leaves behind in a zip. None of it is a page. */
const LITTER = [".ds_store", "thumbs.db", "desktop.ini"];

function decodeBase64(base64: string): Uint8Array {
  const binary = atob(base64);
  const bytes = new Uint8Array(binary.length);
  for (let i = 0; i < binary.length; i++) bytes[i] = binary.charCodeAt(i) & 0xff;
  return bytes;
}

/** Every page in the archive, in the order a reader numbers them. Throws on an
 * archive that cannot be read at all; a single unreadable member is dropped
 * instead, since that is one missing page and not a failed comic. */
function readArchive(bytes: Uint8Array): PageEntry[] {
  const view = new DataView(bytes.buffer, bytes.byteOffset, bytes.byteLength);
  const end = findEnd(view);

  let entries = view.getUint16(end + 10, true);
  let directory = view.getUint32(end + 16, true);

  // Zip64. A comic can pass four gigabytes, and a scanner that writes zip64 for
  // a small archive is not misbehaving either.
  if (entries === 0xffff || directory === WIDE) {
    const locator = end - 20;
    if (locator >= 0 && view.getUint32(locator, true) === SIG_LOCATOR64) {
      const at = wide(view, locator + 8);
      if (at + 56 <= view.byteLength && view.getUint32(at, true) === SIG_END64) {
        entries = wide(view, at + 32);
        directory = wide(view, at + 48);
      }
    }
  }

  const found: PageEntry[] = [];
  let at = directory;
  for (let n = 0; n < entries; n++) {
    if (at + 46 > view.byteLength || view.getUint32(at, true) !== SIG_CENTRAL) break;
    const flags = view.getUint16(at + 8, true);
    const method = view.getUint16(at + 10, true);
    const nameLength = view.getUint16(at + 28, true);
    const extraLength = view.getUint16(at + 30, true);
    const commentLength = view.getUint16(at + 32, true);
    let size = view.getUint32(at + 24, true);
    let compressed = view.getUint32(at + 20, true);
    let header = view.getUint32(at + 42, true);

    const nameAt = at + 46;
    const extraAt = nameAt + nameLength;
    if (extraAt + extraLength > view.byteLength) break;

    // The zip64 extra field carries whatever the 32-bit fields could not, in a
    // fixed order and only for the fields that overflowed.
    if (size === WIDE || compressed === WIDE || header === WIDE) {
      let cursor = extraAt;
      const stop = extraAt + extraLength;
      while (cursor + 4 <= stop) {
        const tag = view.getUint16(cursor, true);
        const length = view.getUint16(cursor + 2, true);
        if (tag !== 0x0001) {
          cursor += 4 + length;
          continue;
        }
        let field = cursor + 4;
        if (size === WIDE && field + 8 <= stop) {
          size = wide(view, field);
          field += 8;
        }
        if (compressed === WIDE && field + 8 <= stop) {
          compressed = wide(view, field);
          field += 8;
        }
        if (header === WIDE && field + 8 <= stop) header = wide(view, field);
        break;
      }
    }

    at = extraAt + extraLength + commentLength;

    // Bit 11 says the name is UTF-8. Anything else is a legacy code page, and
    // decoding it as UTF-8 leaves the ASCII — which is the extension and the
    // digits the order is taken from — intact.
    const name = new TextDecoder("utf-8").decode(bytes.subarray(nameAt, nameAt + nameLength));
    const mime = imageType(name);
    if (!mime || !isPage(name)) continue;
    if (header === WIDE || header + 30 > view.byteLength) continue;

    found.push({
      name,
      mime,
      header,
      compressed,
      method,
      encrypted: (flags & 1) !== 0,
    });
  }

  // The archive's own order means nothing; the filenames are the page numbers.
  found.sort((a, b) => naturalCompare(a.name, b.name) || (a.name < b.name ? -1 : 1));
  return found;
}

function findEnd(view: DataView): number {
  const first = Math.max(0, view.byteLength - MAX_COMMENT - 22);
  let loose = -1;
  for (let at = view.byteLength - 22; at >= first; at--) {
    if (view.getUint32(at, true) !== SIG_END) continue;
    // The comment length has to agree with what is left of the file, or these
    // were four bytes of a drawing that happened to read as the signature.
    if (view.getUint16(at + 20, true) === view.byteLength - at - 22) return at;
    if (loose < 0) loose = at;
  }
  // A record whose comment length is wrong is still the record: writers get
  // that field wrong, and the engine has already parsed this archive once.
  if (loose >= 0) return loose;
  throw new Error("no end of central directory");
}

/** A 64-bit field, refused if it is past what an index can address. */
function wide(view: DataView, at: number): number {
  const value = view.getBigUint64(at, true);
  if (value > BigInt(Number.MAX_SAFE_INTEGER)) throw new Error("offset out of range");
  return Number(value);
}

/** One page, decompressed. */
async function readPage(bytes: Uint8Array, entry: PageEntry): Promise<Blob> {
  if (entry.encrypted) throw new Error("the page is encrypted");
  const view = new DataView(bytes.buffer, bytes.byteOffset, bytes.byteLength);
  if (view.getUint32(entry.header, true) !== SIG_LOCAL) throw new Error("no local header");
  // The local header's own name and extra are not the directory's: a zip may
  // carry a different extra field here, so both lengths are read again.
  const nameLength = view.getUint16(entry.header + 26, true);
  const extraLength = view.getUint16(entry.header + 28, true);
  const from = entry.header + 30 + nameLength + extraLength;
  const to = from + entry.compressed;
  if (to > bytes.byteLength) throw new Error("the page runs past the end of the file");

  const stored = bytes.subarray(from, to);
  if (entry.method === STORED) return new Blob([stored.slice()], { type: entry.mime });
  if (entry.method !== DEFLATED) throw new Error(`compression method ${entry.method}`);
  const inflated = await inflate(stored);
  return new Blob([inflated], { type: entry.mime });
}

/** Raw deflate, as a zip stores it — no zlib header, no gzip wrapper. */
async function inflate(bytes: Uint8Array): Promise<Uint8Array<ArrayBuffer>> {
  if (typeof DecompressionStream === "undefined") throw new Error("no DecompressionStream");
  const source = new ReadableStream<BufferSource>({
    start(controller) {
      // A copy: the stream may outlive the caller's view of the archive.
      controller.enqueue(bytes.slice());
      controller.close();
    },
  });
  const reader = source.pipeThrough(new DecompressionStream("deflate-raw")).getReader();
  const parts: Uint8Array[] = [];
  let total = 0;
  for (;;) {
    const { done, value } = await reader.read();
    if (done || !value) break;
    parts.push(value);
    total += value.byteLength;
  }
  const out = new Uint8Array(total);
  let at = 0;
  for (const part of parts) {
    out.set(part, at);
    at += part.byteLength;
  }
  return out;
}

function basename(name: string): string {
  const cut = Math.max(name.lastIndexOf("/"), name.lastIndexOf("\\"));
  return cut < 0 ? name : name.slice(cut + 1);
}

function imageType(name: string): string | null {
  const base = basename(name);
  const dot = base.lastIndexOf(".");
  if (dot <= 0) return null;
  const extension = base.slice(dot + 1).toLowerCase();
  return IMAGE_TYPES.find(([candidate]) => candidate === extension)?.[1] ?? null;
}

/** A member that is one page of the comic rather than a directory entry or the
 * litter a desktop leaves in a zip. */
function isPage(name: string): boolean {
  if (name.endsWith("/") || name.endsWith("\\")) return false;
  if (name.startsWith("__MACOSX/") || name.includes("/__MACOSX/")) return false;
  const base = basename(name).toLowerCase();
  if (base.length === 0 || base.startsWith("._")) return false;
  return !LITTER.includes(base);
}

/** Compare names the way a reader numbers pages: runs of digits compare as
 * numbers, everything else as folded text. So `page2` precedes `page10`, which
 * plain sorting gets backwards. Mirrors natural_cmp in cbz.rs. */
function naturalCompare(a: string, b: string): number {
  const digits = /^\d+/;
  let x = 0;
  let y = 0;
  while (x < a.length && y < b.length) {
    const left = digits.exec(a.slice(x))?.[0];
    const right = digits.exec(b.slice(y))?.[0];
    if (left !== undefined && right !== undefined) {
      // Compared as text once the padding is off, so a forty-digit page number
      // — which a scanner is perfectly capable of writing — still sorts.
      const one = left.replace(/^0+/, "");
      const two = right.replace(/^0+/, "");
      if (one.length !== two.length) return one.length - two.length;
      if (one !== two) return one < two ? -1 : 1;
      x += left.length;
      y += right.length;
      continue;
    }
    const one = a[x]?.toLowerCase() ?? "";
    const two = b[y]?.toLowerCase() ?? "";
    if (one !== two) return one < two ? -1 : 1;
    x += 1;
    y += 1;
  }
  return a.length - x - (b.length - y);
}
