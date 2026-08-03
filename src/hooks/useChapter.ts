/* One chapter's prose and the reader's marks on it.
 *
 * The prose is not fetched here. It comes out of hooks/useAhead.ts, which keeps
 * the chapter in hand and its two neighbours fetched, parsed and — for the one
 * the reader is walking towards — already set offscreen, so that arriving at a
 * chapter boundary costs a lookup rather than a round trip, a parse and a
 * measurement in the middle of a gesture. This hook is what the reading page
 * asks; that one is where the waiting was taken out.
 *
 * Marks are kept in reading order so their reference numbers are stable, and
 * they are addressed by character offset into the chapter's visible text — the
 * one coordinate that survives a change of window, face or size.
 *
 * They are fetched once per book and not once per chapter. That is not only a
 * round trip saved: the reading surface re-sets its type whenever the marks it
 * was given are a different array, so a fresh list arriving one task after the
 * prose used to measure the whole chapter a second time, at a chapter boundary,
 * for nothing. What comes back here is the same array for the same chapter
 * until a mark actually changes.
 *
 * A mark is made in an ink. A scribe kept four and the reader may too, so the
 * ink travels with the mark from the moment it is made. The page says which
 * one; the default here is only what a caller that has not been told gets. An
 * ink already on the page can be changed without moving the mark, which is what
 * `recolour` does. */

import { useCallback, useEffect, useMemo, useState } from "react";
import { api } from "../lib/ipc";
import type { Ahead, Offsets } from "./useAhead";
import type { Highlight, MarkerInk } from "../types";

export interface ChapterState {
  html: string;
  /** The chapter's visible text, in the surfaces' own coordinate: the string a
   * page's name and every offset on the page are taken against. */
  text: string;
  /** The translation between the surfaces' offsets and the engine's. */
  offsets: Offsets | null;
  marks: Highlight[];
  /** Every mark in the book, for the pages that are not this one. */
  all: Highlight[];
  loading: boolean;
  failed: boolean;
  /** Keep a passage. Resolves with the mark the engine made, so a caller that
   * is about to write against it — the NOTE word on a selection — knows which
   * one to open. Null when the engine refused or there was nothing to keep. */
  mark: (
    start: number,
    end: number,
    text: string,
    ink?: MarkerInk,
  ) => Promise<Highlight | null>;
  annotate: (id: string, note: string | null) => void;
  /** Change the ink of a mark already made. The passage does not move. */
  recolour: (id: string, ink: MarkerInk) => void;
}

/** One array for every chapter with no marks in it, so that the commonest case
 * of all hands the surface the same reference it had before and does not
 * re-set the type. */
const NONE: Highlight[] = [];

export function useChapter(
  bookId: string | null,
  chapter: number,
  ahead: Ahead,
): ChapterState {
  const [all, setAll] = useState<Highlight[]>(NONE);

  /* Everything the chapter is made of, as far as it has been prepared. At a
   * boundary the reader has already crossed into, this is a lookup: the prose
   * is there, the two coordinate tables are built, and neither the fetch nor
   * the parse happens in the task that is turning the page. */
  const ready = ahead.peek(chapter);
  const html = ready?.html ?? "";
  const loading = !ready || (!ready.done && !ready.failed);
  const failed = ready?.failed ?? false;

  /* The book's marks, fetched once for the book. Every chapter's list is cut
   * from this one, and a chapter with none is given the same empty array every
   * time. */
  useEffect(() => {
    if (!bookId) {
      setAll(NONE);
      return;
    }
    let live = true;
    void api()
      .then((engine) => engine.highlights(bookId))
      .then((made) => live && setAll(made.length > 0 ? made : NONE))
      .catch(() => live && setAll(NONE));
    return () => {
      live = false;
    };
  }, [bookId]);

  const marks = useMemo(() => inChapter(all, chapter), [all, chapter]);

  const mark = useCallback(
    (start: number, end: number, text: string, ink: MarkerInk = "rubric") => {
      if (!bookId || end <= start) return Promise.resolve(null);
      return api()
        .then((engine) =>
          engine.addHighlight({ book_id: bookId, chapter, start, end, text, note: null, ink }),
        )
        .then((made) => {
          setAll((current) => [...current, made]);
          return made;
        })
        .catch(() => null);
    },
    [bookId, chapter],
  );

  const annotate = useCallback((id: string, note: string | null) => {
    setAll((current) => current.map((m) => (m.id === id ? { ...m, note } : m)));
    void api()
      .then((engine) => engine.setNote(id, note))
      .catch(() => undefined);
  }, []);

  /* The wash changes under the reader's hand and then the engine is told, as
   * a note is. Nothing about the passage moves: the engine's own set_ink is an
   * update to that one column. */
  const recolour = useCallback((id: string, ink: MarkerInk) => {
    setAll((current) => current.map((m) => (m.id === id ? { ...m, ink } : m)));
    void api()
      .then((engine) => engine.setInk(id, ink))
      .catch(() => undefined);
  }, []);

  return {
    html,
    text: ready?.text ?? "",
    offsets: ready?.offsets ?? null,
    marks,
    all,
    loading,
    failed,
    mark,
    annotate,
    recolour,
  };
}

function inChapter(all: Highlight[], chapter: number): Highlight[] {
  const mine = all.filter((h) => h.chapter === chapter);
  return mine.length > 0 ? mine.sort((a, b) => a.start - b.start) : NONE;
}
