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
    root.dataset.stock = settings.stock;
    root.dataset.face = settings.face;
    root.style.setProperty("--size-body", `${settings.size}px`);
    root.style.setProperty("--leading-body", `${Math.round(settings.size * 1.63)}px`);
    root.style.setProperty("--baseline", `${(settings.size * 1.63) / 2}px`);
    root.style.setProperty("--measure", `${settings.measure}ch`);
  }, [settings]);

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
    </ShellContext.Provider>
  );
}
