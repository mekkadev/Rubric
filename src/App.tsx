/* The spine: which view is on screen, and the settings every view reads.
 *
 * There is no router. A reading application has a small, fixed set of places —
 * the index, a book, the colophon, the settings, the catalogues, the reading
 * log and the studio a book is read aloud in — and a hand-written union is
 * clearer than a dependency.
 *
 * Two other things live here because nothing else is above every view. The
 * first is the reader's typography, which is written onto the document element
 * so that a component reads it through a CSS variable rather than a prop. The
 * second is the command bus: the macOS menu and the strip of words at the foot
 * of the reading page both ask for things — the contents, the marks, a voice —
 * that only the view in front can carry out. */

import {
  createContext,
  useCallback,
  useContext,
  useEffect,
  useMemo,
  useRef,
  useState,
} from "react";
import { api } from "./lib/ipc";
import { DEFAULT_SETTINGS, STOCKS, type Settings, type Stock } from "./types";
import { Index } from "./views/Index";
import { Reader } from "./views/Reader";
import { Colophon } from "./views/Colophon";
import { Settings as SettingsPage } from "./views/Settings";
import { Catalogue } from "./views/Catalogue";
import { Log } from "./views/Log";
import { Studio } from "./views/Studio";
import { Palette } from "./components/Palette";

/* The places there are, and one thing that is not a place.
 *
 * The settings are a sheet laid on the page, not a destination: what is being
 * set is the setting of the page behind, so the page behind stays. It keeps a
 * member of this union because asking for the settings is still an ordinary
 * navigation from anywhere in the product — `go({ kind: "settings" })` — and
 * `go` lays the sheet down instead of travelling. Nothing ever renders it as a
 * view. DESIGN §6. */
/** Characters below which a page of a spread is not worth setting. */
const SPREAD_FLOOR_CHARS = 50;

export type View =
  | { kind: "index" }
  | { kind: "reader"; bookId: string }
  | { kind: "colophon"; bookId: string | null }
  | { kind: "settings"; bookId: string | null }
  | { kind: "catalogue" }
  | { kind: "log"; bookId: string | null }
  /* The studio is a page of one book's apparatus, so it is a place and not a
   * sheet: making an audiobook takes hours, and a reader must be able to leave
   * it and come back. `from` is only the way out — which page the word at the
   * top of it leads back to — because a book reached from the library should
   * return there and one reached from the reading page should return to the
   * page it was left open at. */
  | { kind: "studio"; bookId: string; from?: "reader" | "library" };

/** The settings sheet, over whichever view is in front, and the book it is
 * setting where there is one. */
interface Sheet {
  bookId: string | null;
}

/** Something only the view in front can do. The menu bar and the reading
 * page's furniture both ask for these by name; whoever can answer, answers. */
export type Command = "contents" | "marks" | "find" | "speech";

type Listener = (command: Command) => void;

const listeners = new Set<Listener>();

export function runCommand(command: Command): void {
  for (const listener of [...listeners]) listener(command);
}

export function onCommand(listener: Listener): () => void {
  listeners.add(listener);
  return () => {
    listeners.delete(listener);
  };
}

interface Shell {
  view: View;
  go: (view: View) => void;
  settings: Settings;
  update: (patch: Partial<Settings>) => void;
}

const ShellContext = createContext<Shell | null>(null);

/** Current view, navigation, and the reader's typographic settings. */
export function useShell(): Shell {
  const shell = useContext(ShellContext);
  if (!shell) throw new Error("useShell outside App");
  return shell;
}

/** The range the settings screen offers, so the menu's Larger and Smaller
 * cannot take the body somewhere the screen cannot show. */
const SIZE_MIN = 15;
const SIZE_MAX = 28;

const STOCK_KEYS: readonly string[] = STOCKS.map((stock) => stock.key);

const clamp = (n: number, lo: number, hi: number) => Math.min(hi, Math.max(lo, n));

/* The settings that change how prose is set, and which no stylesheet in the
 * product can know in advance. They are applied to the document element and
 * consumed here, once, rather than by each surface: the paginator, the scroller
 * and the quotations all set the same prose and must set it the same way.
 *
 * A book either indents its paragraphs or spaces them. It never does both, so
 * asking for space takes the indent away. */
const PROSE_RULES = `
:root[data-paragraphs="spaced"] .reader__flow p + p {
  text-indent: 0;
  margin-top: var(--paragraph-space);
}
:root[data-justified="true"] .reader__flow {
  text-align: justify;
}
:root[data-hyphenate="false"] .reader__flow {
  -webkit-hyphens: manual;
  hyphens: manual;
}

/* A fixed-layout book — a scanned PDF, a comic — is a stack of pictures of
 * paper. There is no measure to hold it to and no outer margin to hold notes
 * in, so the reading page drops its canon and gives the whole width to the
 * surface, keeping only the strip of words at the foot. */
.reader.reader--fixed {
  display: flex;
  flex-direction: column;
  padding: 0 0 var(--page-inset-bottom);
}
.reader.reader--fixed > .pdf,
.reader.reader--fixed > .comic {
  flex: 1 1 auto;
  min-height: 0;
}
.reader.reader--fixed > .reader__foot {
  padding-inline: calc(var(--baseline) * 2);
}
`;

export function App() {
  const [view, setView] = useState<View>({ kind: "index" });
  const [sheet, setSheet] = useState<Sheet | null>(null);
  const [settings, setSettings] = useState<Settings>(DEFAULT_SETTINGS);

  // Settings live in the library file, so they survive across machines with it.
  useEffect(() => {
    let live = true;
    api()
      .then((a) => a.settings())
      .then((stored) => live && setSettings(stored))
      .catch(() => undefined);
    return () => {
      live = false;
    };
  }, []);

  // The document element carries the paper stock, the reading face and every
  // measurement the reader can change; each component below reads them through
  // CSS variables rather than props.
  //
  // The baseline is half the leading, and the leading is now the reader's to
  // set. Everything vertical in the product is a multiple of that baseline, so
  // changing the leading re-rules the whole page and not only the text column
  // — which is what a change of leading does to a book.
  useEffect(() => {
    const root = document.documentElement;
    const leading = settings.size * settings.leading;
    root.dataset.face = settings.face;
    root.style.setProperty("--size-body", `${settings.size}px`);
    root.style.setProperty("--leading-body", `${leading}px`);
    root.style.setProperty("--baseline", `${leading / 2}px`);
    root.style.setProperty("--paragraph-space", `${(settings.paragraphSpace * leading) / 2}px`);
    root.dataset.paragraphs = settings.paragraphSpace > 0 ? "spaced" : "indented";
    root.dataset.justified = settings.justified ? "true" : "false";
    root.dataset.hyphenate = settings.hyphenate ? "true" : "false";
  }, [settings]);

  // `auto` follows the system appearance, and keeps following it while the
  // application is open — macOS switches at sunset, and a reader who has not
  // chosen a stock should switch with it rather than be left holding white
  // paper in a dark room.
  useEffect(() => {
    const root = document.documentElement;
    if (settings.stock !== "auto") {
      root.dataset.stock = settings.stock;
      return;
    }
    const dark = window.matchMedia("(prefers-color-scheme: dark)");
    const apply = () => {
      root.dataset.stock = dark.matches ? "night" : "paper";
    };
    apply();
    dark.addEventListener("change", apply);
    return () => dark.removeEventListener("change", apply);
  }, [settings.stock]);

  // The measure is set in characters of prose, so it has to be resolved
  // against the face actually in use. The `ch` unit will not do it: `ch` is
  // the advance of a zero, which in Literata is 18% wider than the average
  // letter — asking for 66ch gets you 78 characters and a measure well past
  // what DESIGN.md §4 allows. Measure the real average advance instead, and
  // do it again whenever the face or the size changes.
  useEffect(() => {
    let live = true;
    const specimen =
      "the quick brown fox jumps over the lazy dog and then some more prose besides";
    const apply = () => {
      if (!live) return;
      const root = document.documentElement;
      const face = getComputedStyle(root).getPropertyValue("--family-reading").trim();
      const context = document.createElement("canvas").getContext("2d");
      if (!context) return;
      context.font = `${settings.size}px ${face}`;
      const advance = context.measureText(specimen).width / specimen.length;
      if (advance > 0) {
        root.style.setProperty("--measure", `${Math.round(settings.measure * advance)}px`);
        // The narrowest a page of a spread may be set. A printed octavo runs
        // to about this, so two pages a little under the asked measure read as
        // a book rather than as a squeeze.
        const floor = Math.min(settings.measure, SPREAD_FLOOR_CHARS);
        root.style.setProperty("--measure-floor", `${Math.round(floor * advance)}px`);
      }
    };
    apply();
    // Before the bundled faces load, the fallback's metrics are the ones
    // measured; redo it once they are ready.
    void document.fonts.ready.then(apply);
    return () => {
      live = false;
    };
  }, [settings.size, settings.measure, settings.face]);

  const update = useCallback((patch: Partial<Settings>) => {
    setSettings((current) => {
      const next = { ...current, ...patch };
      void api().then((a) => a.setSettings(next).catch(() => undefined));
      return next;
    });
  }, []);

  /* Travelling, and the one navigation that is not travel. Asking for the
   * settings lays a sheet on the view in front and leaves it standing: from a
   * book, the book stays open behind it, which is the whole point of setting
   * the type there rather than on a screen of its own; from the library, the
   * library is what it covers. Going anywhere else puts the sheet down first —
   * a sheet belongs to the page it was laid on. */
  const go = useCallback((next: View) => {
    if (next.kind === "settings") {
      setSheet({ bookId: next.bookId });
      return;
    }
    setSheet(null);
    setView(next);
  }, []);

  const close = useCallback(() => setSheet(null), []);

  /* The menu bar mirrors what is already visible inside the window: every one
   * of its items has a word or a screen of its own here, and this is only the
   * other way to reach it. Held in a ref so that registering the listener does
   * not depend on the current view — a Tauri listener is asynchronous to
   * attach and detach, and re-attaching it on every navigation loses events. */
  const menu = useRef<(id: string) => void>(() => undefined);
  menu.current = (id: string) => {
    const bookId = view.kind === "index" || view.kind === "catalogue" ? null : view.bookId;
    switch (id) {
      case "about":
        go({ kind: "colophon", bookId });
        return;
      case "settings":
        go({ kind: "settings", bookId });
        return;
      case "add-book":
        void api()
          .then((engine) => engine.importViaPanel())
          .then((added) => added.length > 0 && go({ kind: "index" }))
          .catch(() => undefined);
        return;
      case "add-from-address":
        // The field that takes an address is at the head of the index.
        go({ kind: "index" });
        return;
      case "open-catalogue":
        go({ kind: "catalogue" });
        return;
      case "library":
        go({ kind: "index" });
        return;
      case "reading-log":
        go({ kind: "log", bookId });
        return;
      /* The studio, for the book in hand. It belongs to one book — what is
       * being rendered is that book's own text — so with no book open there is
       * nothing for the item to act on and it does nothing, exactly as Marks
       * does. The word at the foot of the reading page and the word on the
       * library row are the other two ways in. */
      case "audiobook":
        if (bookId) go({ kind: "studio", bookId, from: "reader" });
        return;
      /* Two ways the book is set out, and both are settings rather than
       * errands: the menu item is a toggle, as the word at the foot of the
       * page is. Neither carries a check mark — the shell would have to be
       * told the state and a stale tick is worse than none — because the page
       * itself says which way it is set. */
      case "contents":
        update({ contents: !settings.contents });
        return;
      case "spread":
        update({ spread: !settings.spread });
        return;
      case "marks":
        runCommand("marks");
        return;
      case "find":
      case "palette":
        runCommand("find");
        return;
      case "speech":
        runCommand("speech");
        return;
      case "text-larger":
        update({ size: clamp(settings.size + 1, SIZE_MIN, SIZE_MAX) });
        return;
      case "text-smaller":
        update({ size: clamp(settings.size - 1, SIZE_MIN, SIZE_MAX) });
        return;
      case "flow":
        update({ flow: settings.flow === "page" ? "scroll" : "page" });
        return;
      default:
        break;
    }
    if (id.startsWith("stock:")) {
      const wanted = id.slice("stock:".length);
      if (STOCK_KEYS.includes(wanted)) update({ stock: wanted as Stock });
    }
  };

  /* The shell's own events. In a plain browser — which is how this interface is
   * developed on any machine — there is no shell and no event module, so the
   * whole of this is skipped and every command remains reachable by the words
   * on screen. */
  useEffect(() => {
    if (typeof window === "undefined" || !("__TAURI_INTERNALS__" in window)) return;
    let live = true;
    const stops: (() => void)[] = [];
    void import("@tauri-apps/api/event")
      .then(async ({ listen }) => {
        const off = await Promise.all([
          listen<string>("rubric://menu", (event) => menu.current(event.payload)),
          listen<string>("rubric://opened", (event) => {
            if (event.payload) go({ kind: "reader", bookId: event.payload });
          }),
        ]);
        if (!live) {
          for (const stop of off) stop();
          return;
        }
        stops.push(...off);
      })
      .catch(() => undefined);
    return () => {
      live = false;
      for (const stop of stops) stop();
    };
  }, [go]);

  const shell = useMemo<Shell>(
    () => ({ view, go, settings, update }),
    [view, go, settings, update],
  );

  return (
    <ShellContext.Provider value={shell}>
      <style>{PROSE_RULES}</style>
      <div className="titlebar-drag" />
      {view.kind === "index" && <Index />}
      {view.kind === "reader" && <Reader bookId={view.bookId} />}
      {view.kind === "colophon" && <Colophon bookId={view.bookId} />}
      {view.kind === "catalogue" && <Catalogue />}
      {view.kind === "log" && <Log bookId={view.bookId} />}
      {view.kind === "studio" && <Studio bookId={view.bookId} from={view.from ?? "reader"} />}
      {/* The settings, laid on the page above rather than in place of it. */}
      {sheet && <SettingsPage bookId={sheet.bookId} onClose={close} />}
      {/* Over whichever page is showing. Draws nothing until it is asked for. */}
      <Palette />
    </ShellContext.Provider>
  );
}
