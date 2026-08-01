/* The strip of words at the foot of the reading page.
 *
 * A book is not a dead end. A printed one puts the way out on the page itself
 * — a running foot, a leader back to the contents, the shelf mark — and this is
 * that: four words at the foot of the page, always drawn, that lead to the
 * contents of the book in hand, to the reader's own marks in it, to the
 * settings, and back to the library. Nothing here is behind a keystroke.
 *
 * It withdraws with the running head while a hand is still, and stays where it
 * is when the reader has asked for the chrome to stay. The folio is set below
 * it: a page carries its number last.
 *
 * The stylesheet is here rather than in src/styles because these are the only
 * rules that draw this strip; every value in it is a token. */

import { useEffect, useState, type ReactNode } from "react";
import { runCommand, useShell } from "../App";

/** How long the one-time line stays before it goes. Long enough to read
 * twice, short enough that it is gone before it is furniture. */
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

/* Words, not icons, and set as page furniture: they belong to the apparatus of
 * the page rather than to the book. DESIGN §9. */
.strip {
  display: flex;
  flex-wrap: wrap;
  align-items: baseline;
  gap: calc(var(--baseline) * 2);
  padding-top: calc(var(--baseline) * 2);
  user-select: none;
}

.strip__word {
  font-family: var(--family);
  cursor: default;
}

.strip__word:hover {
  color: var(--ink);
}

/* The furniture withdraws while the reader is reading, exactly as the running
 * head does, and only when they have asked it to. A cut, not a fade. */
.reader[data-reading="true"] .strip {
  opacity: 0;
  pointer-events: none;
}

/* Said once, on the first book ever opened, and then taken off the page.
 *
 * It goes as a cut. DESIGN §7 allows three animations and a slip of paper
 * being lifted off a page is not one of them; §10.9 asks after exactly this. */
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
  /** The folio, set below the words. */
  children?: ReactNode;
}

export function Furniture({ bookId, onAloud, aloud = false, children }: FurnitureProps) {
  const { go } = useShell();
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

      {hint === "shown" && (
        <p className="strip__hint">
          Turn the page by clicking its outer edge, or with the arrow keys.
          Command-K finds a chapter, a passage or another book.
        </p>
      )}

      <nav className="strip" aria-label="Elsewhere in Rubric">
        <button
          type="button"
          className="furniture strip__word"
          onClick={() => runCommand("contents")}
        >
          Contents
        </button>
        <button
          type="button"
          className="furniture strip__word"
          onClick={() => runCommand("marks")}
        >
          Marks
        </button>
        <button
          type="button"
          className="furniture strip__word"
          onClick={() => go({ kind: "settings", bookId })}
        >
          Settings
        </button>
        <button
          type="button"
          className="furniture strip__word"
          onClick={() => go({ kind: "index" })}
        >
          Library
        </button>
        {/* A voice the reader cannot see the start of does not exist. It is
          * last because it is the only word here that does something to the
          * book rather than leaving it. */}
        {onAloud && (
          <button type="button" className="furniture strip__word" onClick={onAloud}>
            {aloud ? "Stop reading aloud" : "Read aloud"}
          </button>
        )}
      </nav>

      {children}
    </div>
  );
}

/** Whether the opening line has already been said. A webview with no storage —
 * private browsing, a locked profile — answers yes: a reader who cannot be
 * told once is better off never being told than told on every book. */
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
    // Nothing to do: it will simply be said again, on a machine that has
    // already refused to remember anything else.
  }
}
