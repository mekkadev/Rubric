/* The strip of words at the foot of the reading page.
 *
 * A book is not a dead end. A printed one puts the way out on the page itself
 * — a running foot, a leader back to the contents, the shelf mark — and this is
 * that: words at the foot of the page, always drawn. Two of them set the book
 * out: whether its contents stand along the leading edge, and whether it is
 * open at one page or at two. The rest lead away from it — to the reader's own
 * marks, to the settings, to the studio where the book is read aloud into a
 * file of its own, back to the library — and the last one starts a voice.
 * Nothing here is behind a keystroke.
 *
 * The two that set the book out say so: the word is in ink while the thing is
 * on and in the muted ink of the furniture while it is off, which is how the
 * settings sheet and the selection line mark what is in hand. There is no tick
 * and no switch; the page itself is the other half of the answer.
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

/* A word that sets the book out and is presently set that way. Full ink
 * against the muted ink of the rest — the same way the sheet marks the tab it
 * is open at. Not the vermilion: the reader chose it, but it is not a trace of
 * the reader in the book. DESIGN §3. */
.strip__word[aria-pressed="true"] {
  color: var(--ink);
}

/* The furniture withdraws while the reader is reading, exactly as the running
 * head does, and only when they have asked it to. A cut, not a fade.
 *
 * The opening line goes with it. It is furniture too — it is about turning the
 * page, not about the book — and a reader with a still hand who has been left
 * one line of instructions in the middle of an otherwise bare foot is being
 * told the application forgot to clear up. */
.reader[data-reading="true"] .strip,
.reader[data-reading="true"] .strip__hint {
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
  /** Whether this book is set by us at all. A fixed-layout book — a scanned
   * PDF, a comic — is shown rather than set: it has no contents of ours to
   * stand beside it and no measure to open at two pages, so neither word is
   * offered rather than being offered and doing nothing. */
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

      {/* Two of these words set the book out and the rest lead away from it,
        * so the strip is no longer only a way elsewhere. */}
      <nav className="strip" aria-label="The foot of the page">
        {/* The contents stand along the leading edge or they are put away.
          * They are not a palette to search and not a page to travel to: a
          * book's contents page is simply there, and this word is the reader's
          * way of closing it. DESIGN §5b. */}
        {reflowed && (
          <button
            type="button"
            className="furniture strip__word"
            aria-pressed={settings.contents}
            onClick={() => update({ contents: !settings.contents })}
          >
            Contents
          </button>
        )}
        {/* One page or two. The window still has the last word — below the
          * threshold there is no room for a second page at the reader's own
          * measure, and the measure is never squeezed to make one. */}
        {reflowed && (
          <button
            type="button"
            className="furniture strip__word"
            aria-pressed={settings.spread}
            onClick={() => update({ spread: !settings.spread })}
          >
            Spread
          </button>
        )}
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
        {/* Where this book is read aloud into a file of its own: which voice,
          * what it would cost, how far the rendering has got, and the two ways
          * the audiobook leaves the application. It is only offered for a book
          * we set — a scanned page has no words to hand a voice. */}
        {reflowed && (
          <button
            type="button"
            className="furniture strip__word"
            onClick={() => go({ kind: "studio", bookId, from: "reader" })}
          >
            Audiobook
          </button>
        )}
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
