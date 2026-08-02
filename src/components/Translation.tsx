/* The sheet TRANSLATE opens.
 *
 * The passage as it stands, a hairline, what another language makes of it, and
 * a line naming who made it. Nothing else: a translation is a short piece of
 * reading, and it is set as reading — the reading face, the reading measure,
 * the same paper.
 *
 * A sheet by DESIGN §6: opaque, square, one hairline at its edge, no shadow,
 * no blur, no translucency. The page it came from stays where it is beside it.
 *
 * The engine rejects with a plain sentence when no service is configured. That
 * sentence is what the sheet shows, with a line saying where the key goes. An
 * empty result is treated the same way: a blank half-sheet under a passage
 * tells the reader nothing about why. */

import { useEffect, useRef, useState } from "react";
import { useShell } from "../App";
import { api } from "../lib/ipc";
import type { Translation as Translated } from "../types";
import { Button } from "./ui";
import "../styles/selection.css";

/** Where a key goes. The interface never asks for one: a sheet laid over a book
 * is no place to paste a credential, and the engine is what talks to the
 * service. If the engine names it differently, this sentence changes with
 * it. */
const KEY_LOCATION =
  "A key for a translation service is kept with the library, as translate_key.";

/** Said when the service answers with nothing at all. */
const NOTHING = "The service answered with nothing.";

/** Said when a rejection carries no sentence of its own. */
const REFUSED = "The passage was not translated.";

type State =
  | { kind: "working" }
  | { kind: "done"; result: Translated }
  | { kind: "failed"; sentence: string };

export interface TranslationProps {
  /** The passage as it stands, in the book's own language. */
  text: string;
  onClose: () => void;
}

export function Translation({ text, onClose }: TranslationProps) {
  const { settings } = useShell();
  const to = settings.translateTo;
  const [state, setState] = useState<State>({ kind: "working" });
  const sheetRef = useRef<HTMLDivElement | null>(null);

  useEffect(() => {
    let live = true;
    setState({ kind: "working" });
    void api()
      .then((engine) => engine.translate(text, to))
      .then((result) => {
        if (!live) return;
        if (result.text.trim() === "") {
          setState({ kind: "failed", sentence: NOTHING });
          return;
        }
        setState({ kind: "done", result });
      })
      .catch((error: unknown) => {
        if (live) setState({ kind: "failed", sentence: sentenceOf(error) });
      });
    return () => {
      live = false;
    };
  }, [text, to]);

  // The keyboard comes into the sheet when it opens, so Escape and the tab key
  // are about the sheet and not about the page underneath it.
  useEffect(() => {
    sheetRef.current?.focus();
  }, []);

  /* Tell the page underneath that a sheet is down, so it gives up that width
   * and re-sets itself into the paper still showing. Without it the sheet lands
   * halfway across a page and leaves a column of clipped line ends against its
   * edge. The width belongs to selection.css, where the sheet's own width is
   * declared; this says only which sheet is down. */
  useEffect(() => {
    const root = document.documentElement;
    root.dataset.sheet = "translation";
    return () => {
      delete root.dataset.sheet;
    };
  }, []);

  useEffect(() => {
    const onKey = (event: KeyboardEvent) => {
      if (event.key !== "Escape") return;
      event.preventDefault();
      event.stopPropagation();
      onClose();
    };
    window.addEventListener("keydown", onKey, { capture: true });
    return () => window.removeEventListener("keydown", onKey, { capture: true });
  }, [onClose]);

  return (
    /* What falls outside the sheet paints nothing — no tint, no scrim; the page
     * is simply still there. It exists so a click beside the sheet puts it down
     * and reaches nothing behind it. */
    <div
      className="translation"
      onPointerUp={(event) => event.stopPropagation()}
      onPointerDown={(event) => {
        if (event.target === event.currentTarget) onClose();
      }}
    >
      <div
        className="translation__sheet"
        ref={sheetRef}
        tabIndex={-1}
        role="dialog"
        aria-label={`Into ${nameOfLanguage(to)}`}
      >
        <div className="translation__head">
          <span className="translation__title furniture">Into {nameOfLanguage(to)}</span>
          {/* The way off the sheet, and the only thing on it that can be
            * pressed. A word with nothing round it was not enough to say so.
            * DESIGN §6b. */}
          <Button tone="quiet" onClick={onClose}>
            Close
          </Button>
        </div>

        <p className="translation__passage">{text}</p>

        <div className="translation__result">
          {state.kind === "working" && (
            <p className="translation__note">Asking for the passage in {nameOfLanguage(to)}.</p>
          )}

          {state.kind === "done" && (
            <>
              <p className="translation__text" lang={to}>
                {state.result.text}
              </p>
              <p className="translation__service">{serviceLine(state.result)}</p>
            </>
          )}

          {state.kind === "failed" && (
            <>
              <p className="translation__text">{state.sentence}</p>
              <p className="translation__service">{KEY_LOCATION}</p>
            </>
          )}
        </div>
      </div>
    </div>
  );
}

/** Who translated it, said plainly, and where it was translated from when the
 * service reported that too. */
function serviceLine(result: Translated): string {
  const from = result.from ? nameOfLanguage(result.from) : null;
  return from
    ? `From ${from}, by ${result.service}.`
    : `By ${result.service}.`;
}

/** The engine's own sentence. It is written to be read, so it is shown as it
 * came; anything else that reaches here is not, and is replaced. */
function sentenceOf(error: unknown): string {
  const raw =
    error instanceof Error ? error.message : typeof error === "string" ? error : "";
  const sentence = raw.trim();
  return sentence === "" ? REFUSED : sentence;
}

function nameOfLanguage(tag: string): string {
  try {
    return new Intl.DisplayNames(undefined, { type: "language" }).of(tag) ?? tag;
  } catch {
    return tag;
  }
}
