/* Page furniture: the book on one side, the chapter on the other, as a codex
 * sets a verso and a recto. It withdraws while the reader is reading. */

import { useLang } from "../hooks/useLang";

export function RunningHead({ book, chapter }: { book: string; chapter: string | null }) {
  const { t } = useLang();
  return (
    <header className="running-head furniture">
      <span className="running-head__book">{book}</span>
      <span className="running-head__chapter">{chapter ?? t("mark.section")}</span>
    </header>
  );
}
