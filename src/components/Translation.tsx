/* The sheet TRANSLATE opens. The engine rejects with a plain sentence when no
 * service is configured, and that sentence is what the sheet shows, with a line
 * saying where the key goes. An empty result is treated the same way. */

import { useEffect, useRef, useState } from "react";
import { useShell } from "../App";
import { useLang, type Words } from "../hooks/useLang";
import { api } from "../lib/ipc";
import type { Translation as Translated } from "../types";
import { Button } from "./ui";
import "../styles/selection.css";

/* Ours live in the catalogue: `translation.keyLocation`,
 * `translation.nothing`, `translation.refused`. The engine's own refusals are
 * shown as they came. */

type Failure = { key: string } | { engine: string };

type State =
  | { kind: "working" }
  | { kind: "done"; result: Translated }
  | { kind: "failed"; sentence: Failure };

export interface TranslationProps {
  /** The passage as it stands, in the book's own language. */
  text: string;
  onClose: () => void;
}

export function Translation({ text, onClose }: TranslationProps) {
  const { settings } = useShell();
  const words = useLang();
  const { t } = words;
  const to = settings.translateTo;
  const into = nameOfLanguage(words, to);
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
          setState({ kind: "failed", sentence: { key: "translation.nothing" } });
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

  // So Escape and the tab key are about the sheet, not the page underneath.
  useEffect(() => {
    sheetRef.current?.focus();
  }, []);

  /* Tell the page underneath that a sheet is down, so it gives up that width
   * and re-sets itself into the paper still showing. The width belongs to
   * selection.css; this says only which sheet is down. */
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
    /* Paints nothing. It exists so a click beside the sheet puts it down and
     * reaches nothing behind it. */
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
        aria-label={t("translation.into", { language: into })}
      >
        <div className="translation__head">
          <span className="translation__title furniture">
            {t("translation.into", { language: into })}
          </span>
          <Button tone="quiet" onClick={onClose}>
            {t("action.close")}
          </Button>
        </div>

        <p className="translation__passage">{text}</p>

        <div className="translation__result">
          {state.kind === "working" && (
            <p className="translation__note">
              {t("translation.asking", { language: into })}
            </p>
          )}

          {state.kind === "done" && (
            <>
              <p className="translation__text" lang={to}>
                {state.result.text}
              </p>
              <p className="translation__service">{serviceLine(words, state.result)}</p>
            </>
          )}

          {state.kind === "failed" && (
            <>
              <p className="translation__text">
                {"engine" in state.sentence ? state.sentence.engine : t(state.sentence.key)}
              </p>
              <p className="translation__service">{t("translation.keyLocation")}</p>
            </>
          )}
        </div>
      </div>
    </div>
  );
}

/** Who translated it, and where from when the service reported that too. Two
 * whole keys: a language name heading a clause is not one inside it. */
function serviceLine(w: Words, result: Translated): string {
  const from = result.from ? nameOfLanguage(w, result.from) : null;
  return from
    ? w.t("translation.fromByService", { language: from, service: result.service })
    : w.t("translation.byService", { service: result.service });
}

/** The engine's own sentence, shown as it came; anything else is replaced. */
function sentenceOf(error: unknown): Failure {
  const raw =
    error instanceof Error ? error.message : typeof error === "string" ? error : "";
  const sentence = raw.trim();
  return sentence === "" ? { key: "translation.refused" } : { engine: sentence };
}

function nameOfLanguage(w: Words, tag: string): string {
  try {
    return new Intl.DisplayNames(w.tag, { type: "language" }).of(tag) ?? tag;
  } catch {
    return tag;
  }
}
