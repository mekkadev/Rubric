/* Every mark in the open book, set as a page of extracts.
 *
 * The passage keeps the wash it carries in the text, since it is the same
 * trace of the same reader; the note sits under it in muted ink and the folio
 * line names the chapter and how far in it falls. */

import { useCallback, useEffect, useMemo, useState } from "react";
import { api } from "../lib/ipc";
import type { Highlight } from "../types";
import { Button, Row } from "./ui";
import "../styles/colophon.css";

export interface QuotationChapter {
  title: string | null;
  /** Characters of visible text, for the position on the folio line. */
  length: number;
}

interface Props {
  bookId: string;
  /** From the manifest. Empty is tolerated: the folio line simply says less. */
  chapters: readonly QuotationChapter[];
  onOpen: (highlight: Highlight) => void;
  onClose: () => void;
}

/** Keys the page beneath must not act on while this one is in front. */
const HELD = new Set([
  "Escape",
  "ArrowLeft",
  "ArrowRight",
  "ArrowUp",
  "ArrowDown",
  "PageUp",
  "PageDown",
  "Home",
  "End",
  " ",
  "j",
  "k",
]);

export function Quotations({ bookId, chapters, onOpen, onClose }: Props) {
  const [marks, setMarks] = useState<Highlight[]>([]);
  const [loaded, setLoaded] = useState(false);
  const [confirming, setConfirming] = useState<string | null>(null);

  useEffect(() => {
    let live = true;
    setLoaded(false);
    void api()
      .then((engine) => engine.highlights(bookId))
      .then((all) => {
        if (!live) return;
        setMarks([...all].sort((a, b) => a.chapter - b.chapter || a.start - b.start));
        setLoaded(true);
      })
      .catch(() => {
        if (!live) return;
        setMarks([]);
        setLoaded(true);
      });
    return () => {
      live = false;
    };
  }, [bookId]);

  const remove = useCallback((id: string) => {
    setConfirming(null);
    void api()
      .then((engine) => engine.removeHighlight(id))
      .then(() => setMarks((list) => list.filter((mark) => mark.id !== id)))
      .catch(() => undefined);
  }, []);

  // The reading page is still mounted underneath and still listening, so the
  // keys this page answers are taken in the capture phase and stop there.
  useEffect(() => {
    const onKey = (event: KeyboardEvent) => {
      if (!HELD.has(event.key)) return;
      event.stopPropagation();
      if (event.key !== "Escape") return;
      event.preventDefault();
      if (confirming) setConfirming(null);
      else onClose();
    };
    window.addEventListener("keydown", onKey, { capture: true });
    return () => window.removeEventListener("keydown", onKey, { capture: true });
  }, [confirming, onClose]);

  const total = useMemo(
    () => chapters.reduce((sum, chapter) => sum + chapter.length, 0),
    [chapters],
  );

  const place = useCallback(
    (mark: Highlight): string | null => {
      if (total <= 0) return null;
      let before = 0;
      for (let i = 0; i < mark.chapter && i < chapters.length; i++) {
        before += chapters[i]?.length ?? 0;
      }
      const share = (before + mark.start) / total;
      return `${Math.min(100, Math.max(0, Math.round(share * 100)))}%`;
    },
    [chapters, total],
  );

  return (
    <main className="quotations">
      <div className="quotations__head">
        <span className="furniture">quotations</span>
        {marks.length > 0 && (
          <span className="furniture tnum">
            {marks.length === 1 ? "1 extract" : `${marks.length} extracts`}
          </span>
        )}
      </div>

      {loaded && marks.length === 0 && (
        <p className="quotations__empty">
          Nothing marked in this book yet. Select a passage while reading and it will be kept here.
        </p>
      )}

      {marks.length > 0 && (
        <ol className="quotations__list">
          {marks.map((mark) => {
            const chapter = chapters[mark.chapter];
            const where = chapter?.title ?? `Chapter ${mark.chapter + 1}`;
            const share = place(mark);
            const asking = confirming === mark.id;
            return (
              <li className="quotation" key={mark.id}>
                <Row
                  className="quotation__row"
                  label={`Open the passage in ${where}`}
                  onSelect={() => onOpen(mark)}
                  title={
                    <span className="quotation__text">
                      {/* The passage wears the wash it wears in the text: it is
                        * the same trace of the same reader, and the wash belongs
                        * to the words and not to the control around them. */}
                      <span className="quotation__mark">{mark.text}</span>
                    </span>
                  }
                  note={
                    <span className="quotation__under">
                      {mark.note && <span className="quotation__note">{mark.note}</span>}
                      <span className="quotation__folio">
                        <span className="quotation__where">{where}</span>
                        <span className="quotation__rule" aria-hidden="true" />
                        {share && <span className="tnum">{share}</span>}
                      </span>
                    </span>
                  }
                  trailing={
                    asking ? (
                      <>
                        <Button tone="quiet" onClick={() => remove(mark.id)}>
                          Remove it
                        </Button>
                        <Button tone="quiet" onClick={() => setConfirming(null)}>
                          Keep it
                        </Button>
                      </>
                    ) : (
                      <Button
                        tone="quiet"
                        aria-label={`Remove the passage in ${where}`}
                        onClick={() => setConfirming(mark.id)}
                      >
                        Remove
                      </Button>
                    )
                  }
                />
              </li>
            );
          })}
        </ol>
      )}

      <p className="quotations__exit">
        <Button tone="secondary" onClick={onClose}>
          Back to the book
        </Button>
      </p>
    </main>
  );
}
