/* Page furniture: the book on one side, the chapter on the other. It withdraws
 * while the reader is reading. */

import { useLang } from "../hooks/useLang";

export function RunningHead({ book, chapter }: { book: string; chapter: string | null }) {
  const { t } = useLang();
  return (
    <header className="running-head furniture">
      {/* The book's name is the heading of the page it heads. Rendered once,
       * so it is the reading view's only h1 — which is what a screen reader
       * jumps to when it asks what is open. `.furniture` clears the margin a
       * heading would otherwise bring, so this is the same line as before. */}
      <h1 className="running-head__book">{book}</h1>
      <span className="running-head__chapter">{chapter ?? t("mark.section")}</span>
    </header>
  );
}
