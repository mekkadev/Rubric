/* Notes in the outer margin, each set beside the line it belongs to.
 *
 * Two voices share the margin and are never set alike. A footnote is the
 * author's: it is set in ink, with its calling mark in ink, and there is
 * nothing in it to edit. A note is the reader's: it is set in the muted ink of
 * the page furniture and carries the one vermilion anchor on the page.
 *
 * When the window is too narrow to carry an outer margin the same notes become
 * a numbered apparatus at the foot of the page, keyed to reference marks in the
 * text. It never becomes a sidebar and it never becomes a modal. */

import { useLayoutEffect, useRef, useState } from "react";
import "../styles/notes.css";

/** Whose voice the note is in. */
export type NoteKind = "note" | "footnote";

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
  /** The calling mark as the text sets it — `*`, `†` — where it is not the
   * number. Footnotes only: a reader's note is numbered by the page. */
  mark?: string;
}

interface Props {
  notes: Note[];
  collapsed: boolean;
  onNote: (id: string, note: string | null) => void;
}

export function Marginalia({ notes, collapsed, onNote }: Props) {
  const [editing, setEditing] = useState<string | null>(null);
  const hostRef = useRef<HTMLDivElement | null>(null);

  // Notes are placed against their own line, then pushed down out of each
  // other's way — the compositor's job, done here because only we know the
  // rendered heights.
  useLayoutEffect(() => {
    const host = hostRef.current;
    if (!host || collapsed) return;
    const baseline = parseFloat(getComputedStyle(host).getPropertyValue("--baseline")) || 15.5;
    let floor = 0;
    for (const child of Array.from(host.children)) {
      const element = child as HTMLElement;
      const wanted = Number(element.dataset.top ?? 0);
      const top = Math.max(wanted, floor);
      element.style.top = `${top}px`;
      floor = top + Math.ceil(element.offsetHeight / baseline) * baseline + baseline;
    }
  }, [notes, collapsed, editing]);

  if (collapsed) {
    return (
      <div className="reader__notes">
        {notes.map((note) => (
          <p className="apparatus" key={note.id} data-kind={note.kind ?? "note"}>
            <span className="apparatus__index tnum">{note.mark ?? note.index}</span>
            {note.note ?? note.text}
          </p>
        ))}
      </div>
    );
  }

  return (
    <div className="marginalia" ref={hostRef}>
      {notes.map((note) => (
        <div
          className="marginalia__note"
          key={note.id}
          data-top={note.top}
          data-kind={note.kind ?? "note"}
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
