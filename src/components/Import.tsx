/* The import affordance: a field that takes any address, files dropped
 * anywhere on the window, and the native file panel.
 *
 * Everything goes through api(). A book that is still arriving is held here as
 * a pending row so the index can set it in the list straight away; when the
 * engine refuses one, the refusal is kept word for word, beside the address it
 * was refused on, and the row can be run again without retyping anything. */

import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { api } from "../lib/ipc";
import { useLang } from "../hooks/useLang";
import type { Params } from "../lib/i18n";
import { Button, Search } from "./ui";
import type { BookSummary } from "../types";

/** Which of the two importers a pending row belongs to, so it can be run
 * again after a failure. */
export type ImportVia = "url" | "path";

/* A line the desk shows, held as what it means rather than as the words it
 * came out as.
 *
 * Two kinds reach the page and they are not the same kind of thing. Ours is a
 * message in the catalogue, named by key, and it is turned into words at the
 * moment it is set — so a reader who changes the language sees the line change
 * with the rest of the interface rather than keeping the one it was written in.
 * The engine's is a sentence that arrives already written, in whatever language
 * the engine wrote it, and translating it is not this round's work. */
export type Said = { key: string; params?: Params } | { engine: string };

/** A line, in the language the interface is speaking. */
export function say(t: (key: string, params?: Params) => string, said: Said): string {
  return "engine" in said ? said.engine : t(said.key, said.params);
}

export interface PendingImport {
  key: string;
  /** The address or filename — what the reader handed over. */
  title: string;
  /** What was handed over, unabridged: the row names it when the engine
   * refuses it, and a retry repeats exactly this. */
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

/** What the engine said, shown to the reader unchanged. Empty where the
 * refusal carries no sentence of its own — `saidFrom` is what falls back. */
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
  // Retry has to read the row it is repeating without taking the pending list
  // as a dependency, or every arrival would rebuild every handler beneath it.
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

/* The three ways a book gets in, on one line: an address that is typed or
 * pasted, the file panel, and — said in the line under them, because it cannot
 * be pressed — the whole window, which takes anything dropped on it.
 *
 * The address is a Search rather than a Field because Return is what a reader
 * presses after pasting an address, and Search is the field that answers it.
 * Beside it stands the one primary control in the library: adding a book is
 * what this screen exists for. It is disabled while there is nothing to add,
 * and keeps its boundary while it is (DESIGN §6b) — a control that goes away
 * when it cannot be used is a control the reader will look for and not find. */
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
