/* The line of controls a selected passage offers.
 *
 * Its keys are taken in the capture phase, because the reading page turns on
 * `l`, `h`, the arrows and the space bar and listens on the window; without
 * that, LOOK UP would also turn the page. */

import { useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState } from "react";
import { useShell } from "../App";
import { useLang } from "../hooks/useLang";
import { api } from "../lib/ipc";
import { INKS, type MarkerInk } from "../types";
import type { Selected } from "./Paginator";
import { Translation } from "./Translation";
import { Button, Choice } from "./ui";
import "../styles/selection.css";

/** Used only if the document has no `--baseline`, which never happens outside
 * a test renderer. Mirrors tokens.css. */
const FALLBACK_BASELINE = 15.5;

/** A selection this short is a term the dictionary can answer; a longer one is
 * looked up by its first word. macOS defines words and small phrases, not
 * paragraphs. */
const TERM_WORDS = 4;
const TERM_CHARS = 48;

interface Action {
  /** The key that runs it, from the catalogue: it moves with the word when the
   * word is translated. */
  key: string;
  word: string;
  run: () => void;
}

interface Place {
  left: number;
  top: number;
  /** The line sits above the passage because there was no room below it. */
  above: boolean;
}

export interface SelectionProps {
  /** The passage in hand. `x` and `y` are the foot of its last line, in the
   * coordinates of the element the line is positioned in. */
  selected: Selected;
  /** The head of the passage, in the same coordinates, when the caller knows
   * it. Without it the line above is taken to be one line up from the foot. */
  head?: number;
  /** Keep the passage as a mark in the given ink. */
  onMark: (selected: Selected, ink: MarkerInk) => void;
  /** Keep it and open its note for writing. Falls back to marking. */
  onNote?: (selected: Selected, ink: MarkerInk) => void;
  /** Begin reading aloud at the passage; which voice belongs to the page, not
   * to this line. Left out where the book has neither, and then the line does
   * not offer the word. */
  onSpeak?: (selected: Selected) => void;
  /** Take this line off the page. */
  onDismiss: () => void;
}

export function Selection({
  selected,
  head,
  onMark,
  onNote,
  onSpeak,
  onDismiss,
}: SelectionProps) {
  const { settings, update } = useShell();
  const { t } = useLang();
  const lineRef = useRef<HTMLDivElement | null>(null);
  const [place, setPlace] = useState<Place>({
    left: selected.x,
    top: selected.y,
    above: false,
  });
  const [at, setAt] = useState(0);
  const [translating, setTranslating] = useState(false);

  const mark = useCallback(
    (ink: MarkerInk) => {
      onMark(selected, ink);
      onDismiss();
    },
    [onMark, onDismiss, selected],
  );

  /* An ink is chosen by marking in it, and kept as the default for the next
   * mark. */
  const pick = useCallback(
    (ink: MarkerInk) => {
      if (ink !== settings.ink) update({ ink });
      mark(ink);
    },
    [mark, settings.ink, update],
  );

  /** Their order is the order the digits 1–4 pick them in. */
  const inkChips = useMemo(
    () => INKS.map((ink) => ({ value: ink.key, label: t(`ink.${ink.key}`) })),
    [t],
  );

  const actions: Action[] = [
    { key: t("selection.mark.key"), word: t("selection.mark"), run: () => mark(settings.ink) },
    {
      key: t("selection.note.key"),
      word: t("selection.note"),
      run: () => {
        (onNote ?? onMark)(selected, settings.ink);
        onDismiss();
      },
    },
    {
      key: t("selection.copy.key"),
      word: t("selection.copy"),
      run: () => {
        void navigator.clipboard?.writeText(selected.text).catch(() => undefined);
        onDismiss();
      },
    },
    {
      key: t("selection.lookUp.key"),
      word: t("selection.lookUp"),
      run: () => {
        const term = termOf(selected.text);
        if (term) {
          void api()
            .then((engine) => engine.lookUp(term))
            .catch(() => undefined);
        }
        onDismiss();
      },
    },
    {
      key: t("selection.translate.key"),
      word: t("selection.translate"),
      run: () => setTranslating(true),
    },
  ];

  if (onSpeak) {
    actions.push({
      key: t("selection.readAloud.key"),
      word: t("action.readAloud"),
      run: () => {
        onSpeak(selected);
        onDismiss();
      },
    });
  }

  const count = INKS.length + actions.length;

  /** Move the keyboard along the line, in document order: inks, then words. */
  const move = (to: number) => {
    const next = ((to % count) + count) % count;
    setAt(next);
    lineRef.current?.querySelectorAll<HTMLButtonElement>("button")[next]?.focus();
  };

  /** Held in a ref so the handler is registered once: it is a capture-phase
   * listener on the window, and re-attaching it every render would race with
   * the page's own keys. */
  const latest = useRef({ actions, pick, move, dismiss: onDismiss, at, count, translating });
  latest.current = { actions, pick, move, dismiss: onDismiss, at, count, translating };

  useEffect(() => {
    const onKey = (event: KeyboardEvent) => {
      if (event.metaKey || event.ctrlKey || event.altKey) return;
      if (isTyping(event.target)) return;
      const state = latest.current;
      // The sheet is over the line and answers for itself, Escape included.
      if (state.translating) return;

      const stop = () => {
        event.preventDefault();
        event.stopPropagation();
      };

      if (event.key === "Escape") {
        stop();
        state.dismiss();
        return;
      }

      // The arrows belong to the line only while the line has the keyboard;
      // otherwise they are still the reader's way of turning the page.
      if (lineRef.current?.contains(document.activeElement)) {
        switch (event.key) {
          case "ArrowRight":
          case "ArrowDown":
            stop();
            state.move(state.at + 1);
            return;
          case "ArrowLeft":
          case "ArrowUp":
            stop();
            state.move(state.at - 1);
            return;
          case "Home":
            stop();
            state.move(0);
            return;
          case "End":
            stop();
            state.move(state.count - 1);
            return;
          default:
            break;
        }
      }

      if (event.key.length !== 1) return;

      const digit = Number(event.key);
      if (Number.isInteger(digit) && digit >= 1 && digit <= INKS.length) {
        const ink = INKS[digit - 1];
        if (!ink) return;
        stop();
        state.pick(ink.key);
        return;
      }

      const action = state.actions.find((one) => one.key === event.key.toLowerCase());
      if (!action) return;
      stop();
      action.run();
    };

    window.addEventListener("keydown", onKey, { capture: true });
    return () => window.removeEventListener("keydown", onKey, { capture: true });
  }, []);

  /* The line must land on a whole line of the column, so it takes the slot
   * under the passage's last line — `selected.y` is exactly where the next line
   * of type begins — or the slot above its first where the foot of the page
   * leaves no room. Offsetting it by anything less than a whole leading cuts two
   * lines of prose in half instead of covering whole ones.
   *
   * The width is measured rather than guessed: it is six words in whichever
   * language the reader is in. */
  useLayoutEffect(() => {
    const line = lineRef.current;
    if (!line || translating) return;
    const parent = line.offsetParent instanceof HTMLElement ? line.offsetParent : null;
    const leading = baselineOf(line) * 2;
    const box = line.getBoundingClientRect();
    const width = parent ? parent.clientWidth : window.innerWidth;
    const height = parent ? parent.clientHeight : window.innerHeight;

    const left = Math.max(0, Math.min(selected.x, width - box.width));
    const under = selected.y;
    const above = under + box.height > height;
    const top = above
      ? Math.max(0, (head ?? selected.y - leading) - box.height)
      : under;

    setPlace((current) =>
      current.left === left && current.top === top && current.above === above
        ? current
        : { left, top, above },
    );
  }, [selected.x, selected.y, selected.text, head, translating]);

  if (translating) {
    return <Translation text={selected.text} onClose={() => setTranslating(false)} />;
  }

  return (
    <div
      className="selection"
      ref={lineRef}
      role="toolbar"
      aria-orientation="horizontal"
      aria-label={t("selection.label")}
      data-above={place.above ? "true" : "false"}
      style={{ left: `${place.left}px`, top: `${place.top}px` }}
      /* A press inside the line must not collapse the selection it is about,
       * and the reading page must not read the release as a page turn. */
      onPointerDown={(event) => event.preventDefault()}
      onPointerUp={(event) => event.stopPropagation()}
    >
      <Choice
        className="selection__inks"
        label={t("selection.markIn")}
        value={settings.ink}
        options={inkChips}
        onChange={pick}
      />

      {actions.map((action, index) => (
        <Button
          key={action.key}
          tone="quiet"
          className="selection__action"
          aria-keyshortcuts={action.key.toUpperCase()}
          tabIndex={INKS.length + index === at ? 0 : -1}
          onFocus={() => setAt(INKS.length + index)}
          onClick={action.run}
        >
          {action.word}
        </Button>
      ))}
    </div>
  );
}

/** What the dictionary is handed: a short selection whole, a long one by its
 * first word, and either of them without the punctuation it was set with. */
export function termOf(text: string): string {
  const words = text.trim().split(/\s+/).filter(Boolean);
  if (words.length === 0) return "";
  const whole = words.join(" ");
  if (words.length <= TERM_WORDS && whole.length <= TERM_CHARS) return bare(whole);
  return bare(words[0] ?? "");
}

function bare(word: string): string {
  return word.replace(/^[^\p{L}\p{N}]+/u, "").replace(/[^\p{L}\p{N}]+$/u, "");
}

function baselineOf(el: Element): number {
  const raw = getComputedStyle(el).getPropertyValue("--baseline");
  const value = parseFloat(raw);
  return Number.isFinite(value) && value > 0 ? value : FALLBACK_BASELINE;
}

function isTyping(target: EventTarget | null): boolean {
  if (!(target instanceof HTMLElement)) return false;
  return target.isContentEditable || target.tagName === "TEXTAREA" || target.tagName === "INPUT";
}
