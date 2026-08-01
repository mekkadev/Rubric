/* The import affordance: a field that takes any address, files dropped
 * anywhere on the window, and the native file panel.
 *
 * Everything goes through api(). A book that is still arriving is held here as
 * a pending row so the index can set it in the list straight away; when the
 * engine refuses one, the refusal is kept word for word. */

import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { api, type Api } from "../lib/ipc";
import type { BookSummary } from "../types";

export interface PendingImport {
  key: string;
  /** The address or filename — what the reader handed over. */
  title: string;
  words: string;
  failed: boolean;
}

export interface ImportDesk {
  pending: PendingImport[];
  /** A line about the drag, the panel, or the last thing that went wrong. */
  note: string;
  fromUrl: (address: string) => void;
  fromPath: (path: string) => void;
  viaPanel: () => void;
  dismiss: (key: string) => void;
}

/** What the engine said, shown to the reader unchanged. */
export function messageFrom(reason: unknown): string {
  if (typeof reason === "string") return reason;
  if (reason instanceof Error) return reason.message;
  if (reason && typeof reason === "object" && "message" in reason) {
    const message = (reason as { message: unknown }).message;
    if (typeof message === "string") return message;
  }
  return "that did not work";
}

function basename(path: string): string {
  const last = path.split(/[\\/]/).pop();
  return last && last.length > 0 ? last : path;
}

function fetchingWords(address: string): string {
  try {
    return `fetching from ${new URL(address).host}`;
  } catch {
    return "fetching";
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

export function useImport(onImported: (book: BookSummary) => void): ImportDesk {
  const [pending, setPending] = useState<PendingImport[]>([]);
  const [dragging, setDragging] = useState(false);
  const [panelWords, setPanelWords] = useState("");
  const counter = useRef(0);
  const arrived = useRef(onImported);

  useEffect(() => {
    arrived.current = onImported;
  }, [onImported]);

  const begin = useCallback(
    (title: string, words: string, work: (engine: Api) => Promise<BookSummary[]>) => {
      counter.current += 1;
      const key = `pending-${counter.current}`;
      setPending((list) => [{ key, title, words, failed: false }, ...list]);
      api()
        .then(work)
        .then((books) => {
          setPending((list) => list.filter((row) => row.key !== key));
          for (const book of books) arrived.current(book);
        })
        .catch((reason: unknown) => {
          setPending((list) =>
            list.map((row) =>
              row.key === key ? { ...row, failed: true, words: messageFrom(reason) } : row,
            ),
          );
        });
    },
    [],
  );

  const fromUrl = useCallback(
    (address: string) => {
      begin(address, fetchingWords(address), (engine) =>
        engine.importUrl(address).then((book) => [book]),
      );
    },
    [begin],
  );

  const fromPath = useCallback(
    (path: string) => {
      begin(basename(path), "reading the file", (engine) =>
        engine.importPath(path).then((book) => [book]),
      );
    },
    [begin],
  );

  const viaPanel = useCallback(() => {
    setPanelWords("the file panel is open");
    api()
      .then((engine) => engine.importViaPanel())
      .then((books) => {
        setPanelWords("");
        for (const book of books) arrived.current(book);
      })
      .catch((reason: unknown) => setPanelWords(messageFrom(reason)));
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
      note: dragging ? "release to add" : panelWords,
      fromUrl,
      fromPath,
      viaPanel,
      dismiss,
    }),
    [pending, dragging, panelWords, fromUrl, fromPath, viaPanel, dismiss],
  );
}

export function Import({ desk }: { desk: ImportDesk }) {
  const [address, setAddress] = useState("");

  return (
    <form
      className="import"
      onSubmit={(event) => {
        event.preventDefault();
        const typed = address.trim();
        if (typed.length === 0) return;
        desk.fromUrl(typed);
        setAddress("");
      }}
    >
      <input
        className="import-field"
        type="text"
        value={address}
        onChange={(event) => setAddress(event.target.value)}
        placeholder="Paste an address"
        aria-label="Address of a book"
        spellCheck={false}
        autoComplete="off"
      />
      <button type="button" className="import-panel furniture" onClick={desk.viaPanel}>
        choose a file
      </button>
      <p className="import-note">{desk.note}</p>
    </form>
  );
}
