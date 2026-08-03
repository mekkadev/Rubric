/* One chapter's prose and the reader's marks on it. The prose is not fetched
 * here; it comes out of hooks/useAhead.ts.
 *
 * Marks are kept in reading order, so their reference numbers are stable, and
 * fetched once per book rather than per chapter. The identity of the array
 * matters: the reading surface re-sets its type whenever it is handed a
 * different one, so the same chapter must give back the same array until a mark
 * actually changes. */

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
  /** Keep a passage. Resolves with the mark the engine made, so a caller about
   * to write against it knows which one to open, or null if it was refused. */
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

/** One array for every chapter with no marks, so the commonest case hands the
 * surface the same reference it had before and does not re-set the type. */
const NONE: Highlight[] = [];

export function useChapter(
  bookId: string | null,
  chapter: number,
  ahead: Ahead,
): ChapterState {
  const [all, setAll] = useState<Highlight[]>(NONE);

  const ready = ahead.peek(chapter);
  const html = ready?.html ?? "";
  const loading = !ready || (!ready.done && !ready.failed);
  const failed = ready?.failed ?? false;

  /* Fetched once for the book; every chapter's list is cut from this one. */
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

  /* The wash changes under the reader's hand and the engine is told after.
   * Nothing about the passage moves. */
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
