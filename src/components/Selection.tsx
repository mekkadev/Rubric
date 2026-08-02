/* What a selected passage offers.
 *
 * One line of controls on paper, set beside the passage and never over it: the
 * four inks the reader may mark in, as a set of chips, then Mark, Note, Copy,
 * Look up, Translate and Read aloud as quiet buttons. Not nine icons — a word
 * is unambiguous, translatable and searchable, and no one has to learn what a
 * glyph meant to a designer (DESIGN §9, §11).
 *
 * This line is where a boundary matters most in the whole application, because
 * it is the one surface that stands over the prose. Six words in the muted ink
 * on a sheet of the same paper the book is set on is a sentence, and it was
 * read as one. Everything here is now a control from components/ui.tsx: the
 * inks are a Choice, where the ink in hand is a filled chip rather than a
 * darker word, and the six actions are quiet Buttons with a hairline apiece.
 * DESIGN §6b.
 *
 * The inks are named rather than shown as four blocks of pigment. The four
 * marker inks and the vermilion belong to the reader's own marks, and a control
 * — a chip, chosen or not — is not one of the reader's marks (DESIGN §3,
 * §10.2, §10.14). The names are the pigments' own, which is what a scribe would
 * have called for anyway.
 *
 * Choosing an ink is also marking in it: a reader who wants vermilion presses
 * Mark, and a reader who wants ochre presses the Ochre chip. The chip they
 * press becomes the ink the next mark is made in, through settings.ink, so the
 * choice is made once and then forgotten about.
 *
 * Everything here is reachable from the keyboard while the selection stands:
 * the first letter of each word runs it, 1–4 mark in each ink, the arrow keys
 * walk the line, and Escape puts the offer down. The keys are taken in the
 * capture phase, so the page does not also turn when LOOK UP is pressed — `l`
 * is a page forward everywhere else.
 *
 * READ ALOUD is the one word here that does not act on the passage but starts
 * something with it. It begins the reading at the passage rather than at the
 * top of the page, in whichever voice the book has: a rendered audiobook is
 * seeked to that sentence, and a book with no audio is spoken from it. The
 * reader pointed at a place; the difference between the two voices is not
 * theirs to care about and this line does not mention it.
 *
 * The whole line is a sheet by DESIGN §6: the same paper, opaque, square, one
 * hairline, no shadow. */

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
 * paragraphs, and a reader who selected a sentence and asked for a definition
 * meant the thing they were reading, not the sentence. */
const TERM_WORDS = 4;
const TERM_CHARS = 48;

interface Action {
  /** The key that runs it: the first letter of the word, which moves with the
   * word when the word is translated. The catalogue carries both. */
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
  /** Begin reading aloud at the passage.
   *
   * Which voice that is belongs to the page and not to this line: a book the
   * studio has rendered is seeked to the passage in its own audio, and one that
   * has not been is spoken from the passage by the system synthesiser. Either
   * way the reader pointed at a place and the reading begins there, which is
   * the whole of what READ ALOUD promises here.
   *
   * Left out where the book has neither — no rendered audio and no voice on the
   * machine — and then the line does not offer the word. */
  onSpeak?: (selected: Selected) => void;
  /** The offer is done with: the passage stands, or it does not, but this line
   * is no longer on the page. */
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

  /* An ink is chosen by marking in it. The choice is kept as the default for
   * the next mark, which is the only setting a reader changes while reading. */
  const pick = useCallback(
    (ink: MarkerInk) => {
      if (ink !== settings.ink) update({ ink });
      mark(ink);
    },
    [mark, settings.ink, update],
  );

  /** The four pigments, as the chips name them. Their order is the order the
   * digits 1–4 pick them in. */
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
      /* The system dictionary, which is a better dictionary than one we would
       * ship and is already on the machine. macOS shows its own panel. */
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

  /** Move the keyboard along the line. The buttons are in document order, so
   * the inks come first and the words follow them. */
  const move = (to: number) => {
    const next = ((to % count) + count) % count;
    setAt(next);
    lineRef.current?.querySelectorAll<HTMLButtonElement>("button")[next]?.focus();
  };

  /** What the key handler reads. Held in a ref so the handler is registered
   * once: it is a capture-phase listener on the window, and re-attaching it
   * every render would race with the page's own keys. */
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
        // The reading page turns on `l`, `h`, the arrows and the space bar, and
        // it listens on the window. Taken here first, and taken for good.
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

  /* Clear of the passage, and on the grid the passage is set on: the line takes
   * the slot under the last line of the passage, or — where the foot of the
   * page leaves no room for it — the slot above the passage's first line.
   *
   * It has to land on a whole line of the column. `selected.y` is the foot of
   * the passage's last line, which is exactly where the next line of type
   * begins, and the line is two leadings deep now that it holds controls rather
   * than words (selection.css holds its border box to four baselines). Setting
   * it half a leading lower, as it was, cuts two lines of prose in half instead
   * of covering whole ones: the reader was left with the tops of one line
   * showing above the paper and the tails of the next below it.
   *
   * The width is measured rather than guessed, being the width of six words in
   * the reader's own language. */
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
      {/* The ink in hand is the filled chip. Pressing one marks the passage in
        * that ink and keeps it as the ink the next mark is made in. */}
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
