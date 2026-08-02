/* Footnotes, and the resolver that finds them.
 *
 * The parsers rewrite every internal link as `res:<chapter-id>#anchor`. A click
 * on one must not navigate: the target's text is fetched, taken apart here, and
 * set in the outer margin beside the line that called it — which is where a
 * printed book has always put it, and better than the popover other readers
 * show.
 *
 * When the window is too narrow to carry an outer margin the note falls to a
 * band of type at the foot of the page, above the folio. That is the component
 * below. It is a page, not a card: paper, one hairline, no shadow. */

import { useEffect } from "react";
import { useLang } from "../hooks/useLang";
import { Button } from "./ui";
import "../styles/notes.css";

/** A reference as a parser writes it, taken apart. */
export interface Reference {
  /** Chapter the target lives in; null when it is the chapter being read. */
  chapter: string | null;
  /** Fragment without its `#`; null when the reference names a whole chapter. */
  anchor: string | null;
}

/** A note the reading view can set. */
export interface ResolvedNote {
  /** The reference it came from, so a second click on the same call is cheap. */
  reference: string;
  /** The calling mark as the text sets it: `1`, `*`, `†`. */
  mark: string;
  text: string;
}

/** Chapter HTML by the id a `res:` reference names, or null when the book has
 * no such chapter. A null id asks for the chapter being read, which is what a
 * bare `#anchor` refers to. */
export type LoadChapter = (chapterId: string | null) => Promise<string | null>;

/** Resolved notes: chapter id → anchor → text. A miss is kept as null so a
 * broken reference is not fetched again every time it is clicked. */
export type NoteCache = Map<string, Map<string, string | null>>;

/** A cache of its own, for a reading view to hold for as long as a book is
 * open. Chapter ids are only unique within one book. */
export function noteCache(): NoteCache {
  return new Map();
}

const shared: NoteCache = noteCache();

/** The chapter being read, which has no id of its own in a reference. */
const HERE = ".";

export function parseReference(href: string): Reference | null {
  const raw = href.trim();
  if (raw.startsWith("res:")) {
    const rest = raw.slice("res:".length);
    const cut = rest.indexOf("#");
    if (cut < 0) return { chapter: rest || null, anchor: null };
    return {
      chapter: rest.slice(0, cut) || null,
      anchor: rest.slice(cut + 1) || null,
    };
  }
  if (raw.startsWith("#")) return { chapter: null, anchor: raw.slice(1) || null };
  return null;
}

/** The reference a click landed on, or null if it was not on an internal link.
 *
 * The attribute is read raw: `link.href` is resolved against the page address
 * and comes back as something that is no longer a `res:` reference. */
export function referenceAt(target: EventTarget | null): string | null {
  if (!(target instanceof Element)) return null;
  const href = target.closest("a[href]")?.getAttribute("href")?.trim() ?? "";
  return href.startsWith("res:") || href.startsWith("#") ? href : null;
}

/** The text of the element a reference names, or null when there is none.
 *
 * A reference with no anchor names a whole chapter: that is a chapter link and
 * not a note, so it resolves to null and the reading view navigates instead. */
export async function resolveNote(
  reference: string,
  load: LoadChapter,
  cache: NoteCache = shared,
): Promise<string | null> {
  const parsed = parseReference(reference);
  if (!parsed?.anchor) return null;
  const { anchor } = parsed;
  const key = parsed.chapter ?? HERE;

  const known = cache.get(key);
  if (known?.has(anchor)) return known.get(anchor) ?? null;

  let html: string | null = null;
  try {
    html = await load(parsed.chapter);
  } catch {
    html = null;
  }
  const text = html ? noteIn(html, anchor) : null;

  const chapter = cache.get(key) ?? new Map<string, string | null>();
  chapter.set(anchor, text);
  cache.set(key, chapter);
  return text;
}

/** Forget one chapter's notes, or all of them. The chapter being read is
 * `null`, and must be forgotten when the reader moves to another. */
export function forgetNotes(cache: NoteCache = shared, chapter?: string | null): void {
  if (chapter === undefined) cache.clear();
  else cache.delete(chapter ?? HERE);
}

/* ---- Resolution -------------------------------------------------------- */

/** Elements that can hold a note. Anything else the anchor sits on is a mark
 * standing in front of the note rather than the note itself. */
const BLOCK = new Set([
  "ARTICLE",
  "ASIDE",
  "BLOCKQUOTE",
  "DD",
  "DIV",
  "FIGCAPTION",
  "FIGURE",
  "LI",
  "P",
  "SECTION",
  "TD",
  "TH",
]);

/** What a link back to the call is made of: an arrow, or the mark repeated. */
const BACK = /^(back|return|↑|↩|⏎|\^|\*|†|‡|§|¶|\[?\d{1,4}\]?)$/i;

/** How many blocks after a bare anchor are taken to be the note. */
const FOLLOWING = 3;

/** A note longer than this is not a note: the reference landed on a wrapper
 * around half a chapter, and the margin cannot hold it. */
const LONGEST = 1_200;

function noteIn(html: string, anchor: string): string | null {
  if (typeof DOMParser === "undefined") return null;
  const doc = new DOMParser().parseFromString(html, "text/html");
  const target = elementFor(doc, anchor);
  if (!target) return null;
  const block = blockFor(target);
  return clean(textOf(block), anchor) ?? clean(textAfter(block), anchor);
}

/** Not `querySelector`: an id out of a book is not necessarily a valid
 * selector, and escaping it correctly is more work than a scan. */
function elementFor(doc: Document, anchor: string): Element | null {
  const byId = doc.getElementById(anchor);
  if (byId) return byId;
  for (const named of Array.from(doc.querySelectorAll("a[name]"))) {
    if (named.getAttribute("name") === anchor) return named;
  }
  return null;
}

/** The element that actually holds the note. The anchor is as often an empty
 * `<a>` or a `<sup>` in front of the text as it is the note's own block. */
function blockFor(target: Element): Element {
  let node: Element = target;
  while (!BLOCK.has(node.tagName)) {
    const parent = node.parentElement;
    if (!parent || parent.tagName === "BODY" || parent.tagName === "HTML") return node;
    node = parent;
  }
  return node;
}

function textOf(block: Element): string {
  const copy = block.cloneNode(true) as Element;
  // A note nearly always carries a link back to the call. It is apparatus, not
  // the note, and in the margin it would read as part of the sentence.
  for (const link of Array.from(copy.querySelectorAll("a[href]"))) {
    const href = link.getAttribute("href") ?? "";
    if (!href.startsWith("#") && !href.startsWith("res:")) continue;
    if (BACK.test((link.textContent ?? "").trim())) link.remove();
  }
  return copy.textContent ?? "";
}

/** An anchor that marks only the place: the note is the type after it. */
function textAfter(block: Element): string {
  const parts: string[] = [];
  let node = block.nextElementSibling;
  while (node && parts.length < FOLLOWING) {
    const text = textOf(node).trim();
    // An id further down begins the next note; an id on an empty block is that
    // note's own anchor. Books that put an id on every paragraph are common
    // enough that an id alone cannot be the test.
    if (node.id && (parts.length > 0 || !text)) break;
    if (text) parts.push(text);
    node = node.nextElementSibling;
  }
  return parts.join(" ");
}

function clean(raw: string, anchor: string): string | null {
  let text = raw.replace(/\s+/g, " ").trim();
  if (!text) return null;

  // The mark repeated at the head of the note. The margin already carries it.
  text = text.replace(/^[[(]\s*[^\])\s]{1,4}\s*[\])]\s*/, "");
  text = text.replace(/^\d{1,4}\s*[.)]\s*/, "");
  text = text.replace(/^[*†‡§¶]+\s*/, "");
  // A bare number is only the mark when the anchor ends in the same one;
  // otherwise it is a date and belongs to the sentence.
  const digits = /(\d{1,4})$/.exec(anchor)?.[1];
  if (digits) text = text.replace(new RegExp(`^${digits}\\s+`), "");

  text = text.replace(/[\s↑↩⏎]+$/, "").trim();
  if (text.length > LONGEST) {
    const cut = text.lastIndexOf(" ", LONGEST);
    text = `${text.slice(0, cut > 0 ? cut : LONGEST).trimEnd()}…`;
  }
  return text || null;
}

/* ---- The narrow window ------------------------------------------------- */

interface Props {
  /** The note to set, or null when none is open. */
  note: ResolvedNote | null;
  onDismiss: () => void;
}

/** A note at the foot of the page, for a window with no outer margin left. */
export function Footnote({ note, onDismiss }: Props) {
  const { t } = useLang();
  useEffect(() => {
    if (!note) return;
    const onKey = (event: KeyboardEvent) => {
      if (event.key !== "Escape") return;
      event.preventDefault();
      onDismiss();
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [note, onDismiss]);

  if (!note) return null;

  return (
    // The reading view turns the page when the outer thirds are clicked, and it
    // listens on the document; a click inside the note is not a turn.
    <aside className="footnote" onPointerUp={(event) => event.stopPropagation()}>
      <p className="footnote__text">
        <span className="footnote__mark tnum">{note.mark}</span>
        {note.text}
      </p>
      <Button tone="quiet" className="footnote__close" onClick={onDismiss}>
        {t("action.close")}
      </Button>
    </aside>
  );
}
