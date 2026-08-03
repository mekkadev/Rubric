/* The spine: which view is on screen, and the settings every view reads.
 *
 * The reader's typography is written onto the document element here, once, so
 * every surface reads it through a CSS variable rather than a prop and they all
 * set prose the same way. */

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

/** Characters below which a page of a spread is not worth setting. */
const SPREAD_FLOOR_CHARS = 50;

export type View =
  | { kind: "index" }
  | { kind: "reader"; bookId: string }
  | { kind: "colophon"; bookId: string | null }
  | { kind: "settings"; bookId: string | null }
  | { kind: "catalogue" }
  | { kind: "log"; bookId: string | null }
  /* `settings` is never rendered as a view: `go` lays it down as a sheet over
   * whatever is in front. `from` on the studio is only the way out. */
  | { kind: "studio"; bookId: string; from?: "reader" | "library" };

/** The settings sheet, over whichever view is in front, and the book it is
 * setting where there is one. */
interface Sheet {
  bookId: string | null;
}

/** Something only the view in front can do. Asked for by name; whoever can
 * answer, answers. */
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

/* Written here once rather than by each surface: the paginator, the scroller
 * and the quotations all set the same prose and must set it the same way.
 * A book either indents its paragraphs or spaces them, never both. */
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

/* A fixed-layout book has no measure to hold to and no outer margin, so the
 * reading page gives the whole width to the surface. */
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

  // The baseline is half the leading, and everything vertical in the product is
  // a multiple of it, so a change of leading re-rules the whole page.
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

  // `auto` keeps following the system appearance while the application is open,
  // not only at startup.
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

  // The measure is in characters of prose and must be resolved against the face
  // in use. The `ch` unit will not do: it is the advance of a zero, which in
  // Literata is 18% wider than the average letter, so 66ch gets you 78
  // characters. Measure the real average advance instead.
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
        const floor = Math.min(settings.measure, SPREAD_FLOOR_CHARS);
        root.style.setProperty("--measure-floor", `${Math.round(floor * advance)}px`);
      }
    };
    apply();
    // Before the bundled faces load it is the fallback's metrics being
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

  /* Asking for the settings lays a sheet on the view in front and leaves it
   * standing. Going anywhere else puts the sheet down first. */
  const go = useCallback((next: View) => {
    if (next.kind === "settings") {
      setSheet({ bookId: next.bookId });
      return;
    }
    setSheet(null);
    setView(next);
  }, []);

  const close = useCallback(() => setSheet(null), []);

  /* Held in a ref so registering the listener does not depend on the current
   * view: a Tauri listener is asynchronous to attach and detach, and
   * re-attaching it on every navigation loses events. */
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
      // Belongs to one book, so with none open the item does nothing.
      case "audiobook":
        if (bookId) go({ kind: "studio", bookId, from: "reader" });
        return;
      /* Toggles, not errands. Neither carries a check mark: the shell would
       * have to be told the state, and a stale tick is worse than none. */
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

  /* In a plain browser there is no shell and no event module, so all of this is
   * skipped and every command stays reachable by the words on screen. */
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
      {sheet && <SettingsPage bookId={sheet.bookId} onClose={close} />}
      <Palette />
    </ShellContext.Provider>
  );
}
