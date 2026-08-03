/* A field that takes any address, files dropped anywhere on the window, and the
 * native file panel. A book still arriving is held as a pending row; a refused
 * one keeps the refusal word for word and can be run again. */

import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { api } from "../lib/ipc";
import { useLang } from "../hooks/useLang";
import type { Params } from "../lib/i18n";
import { Button, Search } from "./ui";
import type { BookSummary } from "../types";

/** Which of the two importers a pending row belongs to, so it can be run
 * again after a failure. */
export type ImportVia = "url" | "path";

/* Held as what it means rather than as words. Ours is a catalogue key, turned
 * into words when it is set, so it follows a change of language; the engine's
 * arrives already written and is shown as it came. */
export type Said = { key: string; params?: Params } | { engine: string };

/** A line, in the language the interface is speaking. */
export function say(t: (key: string, params?: Params) => string, said: Said): string {
  return "engine" in said ? said.engine : t(said.key, said.params);
}

export interface PendingImport {
  key: string;
  /** The address or filename — what the reader handed over. */
  title: string;
  /** What was handed over, unabridged: a retry repeats exactly this. */
  source: string;
  via: ImportVia;
  words: Said;
  failed: boolean;
}

export interface ImportDesk {
  pending: PendingImport[];
  /** A line about the drag, the panel, or where a file may be dropped. */
  note: Said;
  fromUrl: (address: string) => void;
  fromPath: (path: string) => void;
  viaPanel: () => void;
  /** Run a refused import again, in the row it already holds. */
  retry: (key: string) => void;
  dismiss: (key: string) => void;
}

/** What the engine said, unchanged, or empty where the refusal carries no
 * sentence of its own; `saidFrom` is the fallback. */
export function messageFrom(reason: unknown): string {
  if (typeof reason === "string") return reason;
  if (reason instanceof Error) return reason.message;
  if (reason && typeof reason === "object" && "message" in reason) {
    const message = (reason as { message: unknown }).message;
    if (typeof message === "string") return message;
  }
  return "";
}

/** The same refusal as a line the page can set: the engine's own sentence
 * where it wrote one, and our own words where it did not. */
export function saidFrom(reason: unknown): Said {
  const words = messageFrom(reason).trim();
  return words === "" ? { key: "error.unknown" } : { engine: words };
}

function basename(path: string): string {
  const last = path.split(/[\\/]/).pop();
  return last && last.length > 0 ? last : path;
}

function fetchingWords(address: string): Said {
  try {
    return { key: "fetch.fromHost", params: { host: new URL(address).host } };
  } catch {
    return { key: "fetch.working" };
  }
}

/** Paths are what the engine imports; a browser drop has only a name. */
function pathOf(file: File): string {
  const carried = (file as File & { path?: string }).path;
  return typeof carried === "string" && carried.length > 0 ? carried : file.name;
}

function carriesFiles(transfer: DataTransfer | null): boolean {
  return !!transfer && Array.from(transfer.types).includes("Files");
}

const IDLE: Said = { key: "import.idle" };

export function useImport(onImported: (book: BookSummary) => void): ImportDesk {
  const [pending, setPending] = useState<PendingImport[]>([]);
  const [dragging, setDragging] = useState(false);
  const [panelWords, setPanelWords] = useState<Said | null>(null);
  const counter = useRef(0);
  const arrived = useRef(onImported);
  // Retry reads the row it is repeating without taking the pending list as a
  // dependency, or every arrival would rebuild every handler beneath it.
  const held = useRef<PendingImport[]>([]);

  useEffect(() => {
    arrived.current = onImported;
  }, [onImported]);

  useEffect(() => {
    held.current = pending;
  }, [pending]);

  const start = useCallback((key: string, via: ImportVia, source: string, title: string) => {
    const row: PendingImport = {
      key,
      title,
      source,
      via,
      words: via === "url" ? fetchingWords(source) : { key: "import.readingFile" },
      failed: false,
    };
    setPending((list) =>
      list.some((there) => there.key === key)
        ? list.map((there) => (there.key === key ? row : there))
        : [row, ...list],
    );
    api()
      .then((engine) => (via === "url" ? engine.importUrl(source) : engine.importPath(source)))
      .then((book) => {
        setPending((list) => list.filter((held) => held.key !== key));
        arrived.current(book);
      })
      .catch((reason: unknown) => {
        setPending((list) =>
          list.map((there) =>
            there.key === key ? { ...there, failed: true, words: saidFrom(reason) } : there,
          ),
        );
      });
  }, []);

  const fromUrl = useCallback(
    (address: string) => {
      counter.current += 1;
      start(`pending-${counter.current}`, "url", address, address);
    },
    [start],
  );

  const fromPath = useCallback(
    (path: string) => {
      counter.current += 1;
      start(`pending-${counter.current}`, "path", path, basename(path));
    },
    [start],
  );

  const retry = useCallback(
    (key: string) => {
      const row = held.current.find((candidate) => candidate.key === key);
      if (row) start(row.key, row.via, row.source, row.title);
    },
    [start],
  );

  const viaPanel = useCallback(() => {
    setPanelWords({ key: "import.panelOpen" });
    api()
      .then((engine) => engine.importViaPanel())
      .then((books) => {
        setPanelWords(null);
        for (const book of books) arrived.current(book);
      })
      .catch((reason: unknown) => setPanelWords(saidFrom(reason)));
  }, []);

  const dismiss = useCallback((key: string) => {
    setPending((list) => list.filter((row) => row.key !== key));
  }, []);

  useEffect(() => {
    const over = (event: DragEvent) => {
      if (!carriesFiles(event.dataTransfer)) return;
      event.preventDefault();
      setDragging(true);
    };
    const leave = (event: DragEvent) => {
      if (event.relatedTarget === null) setDragging(false);
    };
    const drop = (event: DragEvent) => {
      setDragging(false);
      const files = Array.from(event.dataTransfer?.files ?? []);
      if (files.length === 0) return;
      event.preventDefault();
      for (const file of files) fromPath(pathOf(file));
    };
    window.addEventListener("dragover", over);
    window.addEventListener("dragleave", leave);
    window.addEventListener("drop", drop);
    return () => {
      window.removeEventListener("dragover", over);
      window.removeEventListener("dragleave", leave);
      window.removeEventListener("drop", drop);
    };
  }, [fromPath]);

  // Under the desktop shell the webview intercepts drops itself, and it is the
  // only place a real path on disk is available.
  useEffect(() => {
    if (typeof window === "undefined" || !("__TAURI_INTERNALS__" in window)) return;
    let live = true;
    let stop: (() => void) | null = null;
    void import("@tauri-apps/api/webview")
      .then(({ getCurrentWebview }) =>
        getCurrentWebview().onDragDropEvent((event) => {
          const drag = event.payload;
          if (drag.type === "enter" || drag.type === "over") {
            setDragging(true);
          } else if (drag.type === "leave") {
            setDragging(false);
          } else {
            setDragging(false);
            for (const path of drag.paths) fromPath(path);
          }
        }),
      )
      .then((unlisten) => {
        if (live) stop = unlisten;
        else unlisten();
      })
      .catch(() => undefined);
    return () => {
      live = false;
      stop?.();
    };
  }, [fromPath]);

  return useMemo(
    () => ({
      pending,
      note: dragging ? { key: "import.release" } : (panelWords ?? IDLE),
      fromUrl,
      fromPath,
      viaPanel,
      retry,
      dismiss,
    }),
    [pending, dragging, panelWords, fromUrl, fromPath, viaPanel, retry, dismiss],
  );
}

/* The three ways a book gets in: a typed address, the file panel, and a drop
 * anywhere on the window. A Search rather than a Field, because Search is what
 * answers the Return a reader presses after pasting an address. */
export function Import({ desk }: { desk: ImportDesk }) {
  const { t } = useLang();
  const [address, setAddress] = useState("");
  const typed = address.trim();

  const add = () => {
    if (typed.length === 0) return;
    desk.fromUrl(typed);
    setAddress("");
  };

  return (
    <div className="import">
      <Search
        className="import-address"
        aria-label={t("import.address")}
        placeholder={t("import.addressPlaceholder")}
        hint={say(t, desk.note)}
        value={address}
        spellCheck={false}
        autoComplete="off"
        onChange={(event) => setAddress(event.target.value)}
        onSubmit={add}
      />
      <Button tone="primary" onClick={add} disabled={typed.length === 0}>
        {t("import.add")}
      </Button>
      <Button tone="secondary" onClick={desk.viaPanel}>
        {t("import.chooseFile")}
      </Button>
    </div>
  );
}
