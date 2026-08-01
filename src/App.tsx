/* The spine: which view is on screen, and the settings every view reads.
 *
 * There is no router. A reading application has three places — the index, a
 * book, and the colophon — and a hand-written union is clearer than a
 * dependency. */

import { createContext, useCallback, useContext, useEffect, useMemo, useState } from "react";
import { api } from "./lib/ipc";
import { DEFAULT_SETTINGS, type Settings } from "./types";
import { Index } from "./views/Index";
import { Reader } from "./views/Reader";
import { Colophon } from "./views/Colophon";
import { Palette } from "./components/Palette";

export type View =
  | { kind: "index" }
  | { kind: "reader"; bookId: string }
  | { kind: "colophon"; bookId: string | null };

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

export function App() {
  const [view, setView] = useState<View>({ kind: "index" });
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

  // The document element carries the paper stock and reading face; every
  // component below reads them through CSS variables rather than props.
  useEffect(() => {
    const root = document.documentElement;
    root.dataset.face = settings.face;
    root.style.setProperty("--size-body", `${settings.size}px`);
    root.style.setProperty("--leading-body", `${Math.round(settings.size * 1.63)}px`);
    root.style.setProperty("--baseline", `${(settings.size * 1.63) / 2}px`);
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

  const go = useCallback((next: View) => setView(next), []);

  const shell = useMemo<Shell>(
    () => ({ view, go, settings, update }),
    [view, go, settings, update],
  );

  return (
    <ShellContext.Provider value={shell}>
      <div className="titlebar-drag" />
      {view.kind === "index" && <Index />}
      {view.kind === "reader" && <Reader bookId={view.bookId} />}
      {view.kind === "colophon" && <Colophon bookId={view.bookId} />}
      {/* Over whichever page is showing, and the only way to the colophon and
        * the quotations. Draws nothing until it is asked for. */}
      <Palette />
    </ShellContext.Provider>
  );
}
