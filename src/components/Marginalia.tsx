/* Notes in the outer margin, each beside the line it belongs to. Two voices
 * share it: the author's footnotes, set in ink with nothing to edit, and the
 * reader's own notes, set in muted ink and anchored in the ink of the mark they
 * belong to. Where there is no margin they become a numbered apparatus at the
 * foot of the page. */

import { useEffect, useLayoutEffect, useRef, useState } from "react";
import type { MarkerInk } from "../types";
import "../styles/notes.css";

/** Whose voice the note is in. */
export type NoteKind = "note" | "footnote";

/* One rule per ink rather than one --marker on the margin: a var() inside a
 * custom property is substituted where the property is declared, not where it
 * is used, so a single --marker would come out vermilion four times.
 *
 * These rules are here rather than in src/styles because this is the only file
 * that colours an anchor. */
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
  /** The ink of the mark this note belongs to. The reader's notes only. */
  ink?: MarkerInk;
  /** The calling mark as the text sets it — `*`, `†`. Footnotes only. */
  mark?: string;
}

interface Props {
  notes: Note[];
  collapsed: boolean;
  onNote: (id: string, note: string | null) => void;
  /** A note to open for writing, named by the mark it belongs to. */
  opened?: string | null;
}

export function Marginalia({ notes, collapsed, onNote, opened = null }: Props) {
  const [editing, setEditing] = useState<string | null>(null);
  const hostRef = useRef<HTMLDivElement | null>(null);

  /* A mark made a moment ago reaches the margin only once the type has been
   * measured around it, so the field opens by name and waits for it. */
  useEffect(() => {
    if (opened) setEditing(opened);
  }, [opened]);

  // Placed against their own line, then pushed down out of each other's way.
  useLayoutEffect(() => {
    const host = hostRef.current;
    if (!host || collapsed) return;
    const baseline = parseFloat(getComputedStyle(host).getPropertyValue("--baseline")) || 15.5;
    let floor = 0;
    // The margin's other child is the <style> above, which draws nothing and
    // must not take a place in the column.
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
