/* Page furniture: the book on one side, the chapter on the other, as a codex
 * sets a verso and a recto. It withdraws while the reader is reading. */

export function RunningHead({ book, chapter }: { book: string; chapter: string | null }) {
  return (
    <header className="running-head furniture">
      <span className="running-head__book">{book}</span>
      <span className="running-head__chapter">{chapter ?? "§"}</span>
    </header>
  );
}
