/* The strip at the foot of the reading page. The two settings that lay the book
 * out are Toggles; the five that lead away are quiet Buttons.
 *
 * The stylesheet is here rather than in src/styles because these are the only
 * rules that draw this strip. Every value in it is a token. */

import { useEffect, useState, type ReactNode } from "react";
import { runCommand, useShell } from "../App";
import { useLang } from "../hooks/useLang";
import { Button, Toggle } from "./ui";

/** How long the one-time line stays before it goes. */
const HINT_SHOWN = 7_000;

/** That the opening line has been shown. A reader sees it once, on the first
 * book they ever open, and never again. */
const HINT_KEY = "rubric.opening-line";

const CSS = `
.reader__foot {
  grid-area: folio;
  display: flex;
  flex-direction: column;
  min-width: 0;
}

/* The controls are set on one bottom edge, so the two toggles carry their names
 * above the row and everything pressable stands on the same line. The gap down
 * plus a control's own height makes each wrapped row four baselines, which is
 * two lines of the book above it. */
.strip {
  display: flex;
  flex-wrap: wrap;
  align-items: flex-end;
  gap: calc(var(--baseline) * 1.5) calc(var(--baseline) * 0.75);
  padding-top: calc(var(--baseline) * 2);
  user-select: none;
}

/* The furniture withdraws while the reader is reading, as the running head
 * does, and only when they have asked it to. A cut, not a fade. The opening
 * line goes with it. */
.reader[data-reading="true"] .strip,
.reader[data-reading="true"] .strip__hint {
  opacity: 0;
  pointer-events: none;
}

/* Said once, on the first book ever opened, then taken off the page as a cut. */
.strip__hint {
  margin: 0;
  padding-top: calc(var(--baseline) * 2);
  font-family: var(--family);
  font-size: var(--size-marginalia);
  line-height: var(--baseline);
  color: var(--ink-muted);
}
`;

export interface FurnitureProps {
  /** The book being read, so Settings and the marks lead back to it. */
  bookId: string;
  /** Start or stop a voice. Absent where the machine has none, in which case
   * no word offers it. */
  onAloud?: () => void;
  /** Whether a voice is running, so the word says what pressing it does. */
  aloud?: boolean;
  /** Whether this book is reflowed. A fixed-layout book has no contents of
   * ours and no measure to open at two pages, so neither toggle is offered. */
  reflowed?: boolean;
  /** The folio, set below the words. */
  children?: ReactNode;
}

export function Furniture({
  bookId,
  onAloud,
  aloud = false,
  reflowed = true,
  children,
}: FurnitureProps) {
  const { go, settings, update } = useShell();
  const { t } = useLang();
  const [hint, setHint] = useState<"shown" | "gone">(() => (saidAlready() ? "gone" : "shown"));

  useEffect(() => {
    if (hint !== "shown") return;
    remember();
    const gone = window.setTimeout(() => setHint("gone"), HINT_SHOWN);
    return () => window.clearTimeout(gone);
  }, [hint]);

  return (
    <div className="reader__foot">
      <style>{CSS}</style>

      {hint === "shown" && <p className="strip__hint">{t("furniture.hint")}</p>}

      <nav className="strip" aria-label={t("furniture.label")}>
        {reflowed && (
          <Toggle
            label={t("contents.name")}
            showLabel
            checked={settings.contents}
            words={[t("settings.contents.away"), t("furniture.contents.standing")]}
            onChange={(next) => update({ contents: next })}
          />
        )}
        {/* The window still has the last word: below the threshold there is no
          * room for a second page at the reader's own measure. */}
        {reflowed && (
          <Toggle
            label={t("settings.spread")}
            showLabel
            checked={settings.spread}
            words={[t("settings.spread.one"), t("settings.spread.two")]}
            onChange={(next) => update({ spread: next })}
          />
        )}
        <Button tone="quiet" onClick={() => runCommand("marks")}>
          {t("action.marks")}
        </Button>
        <Button tone="quiet" onClick={() => go({ kind: "settings", bookId })}>
          {t("nav.settings")}
        </Button>
        <Button tone="quiet" onClick={() => go({ kind: "index" })}>
          {t("nav.library")}
        </Button>
        {reflowed && (
          <Button tone="quiet" onClick={() => go({ kind: "studio", bookId, from: "reader" })}>
            {t("action.audiobook")}
          </Button>
        )}
        {onAloud && (
          <Button tone="quiet" onClick={onAloud}>
            {aloud ? t("action.stopReadingAloud") : t("action.readAloud")}
          </Button>
        )}
      </nav>

      {children}
    </div>
  );
}

/** Whether the opening line has already been said. A webview with no storage
 * answers yes, so it is never said rather than said on every book. */
function saidAlready(): boolean {
  try {
    return window.localStorage.getItem(HINT_KEY) !== null;
  } catch {
    return true;
  }
}

function remember(): void {
  try {
    window.localStorage.setItem(HINT_KEY, "said");
  } catch {
    // Storage can be refused or full. The cost of losing this is the hint
    // being shown once more, which is not worth telling anyone about.
  }
}
