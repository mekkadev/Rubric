/* One line of the index: title, author, and the folio.
 *
 * The right-hand column carries the percentage read; while a book is arriving,
 * or when a removal is waiting to be confirmed, the middle column carries words
 * instead of the author. */

export type EntryState =
  | { kind: "ready" }
  | { kind: "working"; words: string }
  | { kind: "failed"; words: string }
  | { kind: "confirming" };

export interface EntryProps {
  domId: string;
  title: string;
  authors: string[];
  /** Of the whole book, 0–1. Null for a book that has not been opened. */
  percent: number | null;
  state: EntryState;
  selected: boolean;
  /** Shown in the outer margin. Null unless this entry is the revealed one. */
  cover: string | null;
  onOpen: () => void;
  onHover: (over: boolean) => void;
}

const CONFIRM = "press enter to remove, escape to keep";

function folio(percent: number | null): string {
  if (percent === null) return "";
  return `${Math.min(100, Math.max(0, Math.round(percent * 100)))}%`;
}

export function Entry(props: EntryProps) {
  const { state } = props;
  const words =
    state.kind === "ready" ? null : state.kind === "confirming" ? CONFIRM : state.words;

  return (
    <li
      id={props.domId}
      className="entry"
      role="option"
      aria-selected={props.selected}
      data-selected={props.selected || undefined}
      data-muted={state.kind === "working" || state.kind === "failed" || undefined}
      onClick={props.onOpen}
      onMouseEnter={() => props.onHover(true)}
      onMouseLeave={() => props.onHover(false)}
    >
      <span className="entry-title">{props.title}</span>
      {words === null ? (
        <span className="entry-author">{props.authors.join(", ")}</span>
      ) : (
        <span className="entry-words">{words}</span>
      )}
      <span className="entry-folio tnum">{folio(props.percent)}</span>
      {props.cover !== null && <img className="entry-cover" src={props.cover} alt="" />}
    </li>
  );
}
