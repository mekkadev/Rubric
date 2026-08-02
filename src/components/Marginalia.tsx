/* Notes in the outer margin, each set beside the line it belongs to.
 *
 * Two voices share the margin and are never set alike. A footnote is the
 * author's: it is set in ink, with its calling mark in ink, and there is
 * nothing in it to edit. A note is the reader's: it is set in the muted ink of
 * the page furniture and its anchor carries the ink of the mark it belongs to —
 * a scribe kept four and the reader may too, so a note against an ochre mark is
 * anchored in ochre and not in the vermilion (DESIGN §3).
 *
 * When the window is too narrow to carry an outer margin the same notes become
 * a numbered apparatus at the foot of the page, keyed to reference marks in the
 * text. It never becomes a sidebar and it never becomes a modal. */

import { useEffect, useLayoutEffect, useRef, useState } from "react";
import type { MarkerInk } from "../types";
import "../styles/notes.css";

/** Whose voice the note is in. */
export type NoteKind = "note" | "footnote";

/* The four inks, derived exactly as the settings sheet and the selection line
 * derive them, so a mark, the block that promised it and the anchor beside it
 * are all the same colour. The ink is set on the note and inherited from there;
 * it cannot be held in a single custom property, because a var() inside a
 * custom property is substituted where the property is declared and not where
 * it is used — one --marker on the margin would be the vermilion four times.
 *
 * The four pigments are named in base.css, from DESIGN §3; the vermilion is the
 * stock's own.
 *
 * These rules are here rather than in src/styles because they are the only
 * rules that colour an anchor, and this is the only file that sets one. */
const CSS = `
.marginalia__note[data-ink="rubric"],
.apparatus[data-ink="rubric"] {
  --marker: var(--ink-rubric);
}

.marginalia__note[data-ink="ochre"],
.apparatus[data-ink="ochre"] {
  --marker: var(--ink-ochre);
}

.marginalia__note[data-ink="verdigris"],
.apparatus[data-ink="verdigris"] {
  --marker: var(--ink-verdigris);
}

.marginalia__note[data-ink="azure"],
.apparatus[data-ink="azure"] {
  --marker: var(--ink-azure);
}

.marginalia__note[data-ink] .marginalia__anchor,
.apparatus[data-ink] .apparatus__index {
  color: var(--marker);
}
`;

export interface Note {
  id: string;
  /** Its number within the chapter, used when the margin collapses. */
  index: number;
  /** Distance from the top of the text area, already snapped to the baseline. */
  top: number;
  text: string;
  note: string | null;
  /** Defaults to the reader's own. */
  kind?: NoteKind;
  /** The ink of the mark this note belongs to. The reader's notes only: the
   * author's footnotes are set in ink like the rest of the book. */
  ink?: MarkerInk;
  /** The calling mark as the text sets it — `*`, `†` — where it is not the
   * number. Footnotes only: a reader's note is numbered by the page. */
  mark?: string;
}

interface Props {
  notes: Note[];
  collapsed: boolean;
  onNote: (id: string, note: string | null) => void;
  /** A note to open for writing, named by the mark it belongs to. The page
   * asks for this when a passage was kept in order to be written against. */
  opened?: string | null;
}

export function Marginalia({ notes, collapsed, onNote, opened = null }: Props) {
  const [editing, setEditing] = useState<string | null>(null);
  const hostRef = useRef<HTMLDivElement | null>(null);

  /* The page asked for one to be open. It may not have been set yet — a mark
   * made a moment ago reaches the margin only once the type has been measured
   * around it — so the field opens by name and waits for the note to arrive. */
  useEffect(() => {
    if (opened) setEditing(opened);
  }, [opened]);

  // Notes are placed against their own line, then pushed down out of each
  // other's way — the compositor's job, done here because only we know the
  // rendered heights.
  useLayoutEffect(() => {
    const host = hostRef.current;
    if (!host || collapsed) return;
    const baseline = parseFloat(getComputedStyle(host).getPropertyValue("--baseline")) || 15.5;
    let floor = 0;
    // The notes themselves, in document order. The margin holds one other
    // child — the rules that colour the anchors — and it draws nothing and
    // takes up no room, so it must not take a place in the column either.
    for (const element of Array.from(host.querySelectorAll<HTMLElement>(".marginalia__note"))) {
      const wanted = Number(element.dataset.top ?? 0);
      const top = Math.max(wanted, floor);
      element.style.top = `${top}px`;
      floor = top + Math.ceil(element.offsetHeight / baseline) * baseline + baseline;
    }
  }, [notes, collapsed, editing]);

  if (collapsed) {
    return (
      <div className="reader__notes">
        <style>{CSS}</style>
        {notes.map((note) => (
          <p
            className="apparatus"
            key={note.id}
            data-kind={note.kind ?? "note"}
            data-ink={note.kind === "footnote" ? undefined : (note.ink ?? "rubric")}
          >
            <span className="apparatus__index tnum">{note.mark ?? note.index}</span>
            {note.note ?? note.text}
          </p>
        ))}
      </div>
    );
  }

  return (
    <div className="marginalia" ref={hostRef}>
      <style>{CSS}</style>
      {notes.map((note) => (
        <div
          className="marginalia__note"
          key={note.id}
          data-top={note.top}
          data-kind={note.kind ?? "note"}
          data-ink={note.kind === "footnote" ? undefined : (note.ink ?? "rubric")}
        >
          <span className="marginalia__anchor tnum">{note.mark ?? note.index}</span>
          {note.kind === "footnote" ? (
            <span className="marginalia__text">{note.text}</span>
          ) : editing === note.id ? (
            <textarea
              className="marginalia__field"
              defaultValue={note.note ?? ""}
              autoFocus
              rows={3}
              onBlur={(event) => {
                onNote(note.id, event.currentTarget.value.trim() || null);
                setEditing(null);
              }}
              onKeyDown={(event) => {
                if (event.key === "Escape") event.currentTarget.blur();
              }}
            />
          ) : (
            <button className="marginalia__text" onClick={() => setEditing(note.id)}>
              {note.note ?? note.text}
            </button>
          )}
        </div>
      ))}
    </div>
  );
}
