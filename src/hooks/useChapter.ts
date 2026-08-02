/* One chapter's prose and the reader's marks on it.
 *
 * Marks are kept in reading order so their reference numbers are stable, and
 * they are addressed by character offset into the chapter's visible text — the
 * one coordinate that survives a change of window, face or size.
 *
 * A mark is made in an ink. A scribe kept four and the reader may too, so the
 * ink travels with the mark from the moment it is made — DESIGN §3. The page
 * says which one; the default here is only what a caller that has not been
 * told gets. An ink already on the page can be changed without moving the
 * mark, which is what `recolour` does. */

import { useCallback, useEffect, useState } from "react";
import { api } from "../lib/ipc";
import type { Highlight, MarkerInk } from "../types";

export interface ChapterState {
  html: string;
  marks: Highlight[];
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

export function useChapter(bookId: string | null, chapter: number): ChapterState {
  const [html, setHtml] = useState("");
  const [marks, setMarks] = useState<Highlight[]>([]);
  const [loading, setLoading] = useState(true);
  const [failed, setFailed] = useState(false);

  useEffect(() => {
    if (!bookId) return;
    let live = true;
    setLoading(true);
    setFailed(false);
    void api()
      .then((engine) => engine.chapterHtml(bookId, chapter))
      .then((text) => {
        if (!live) return;
        setHtml(text);
        setLoading(false);
      })
      .catch(() => {
        if (!live) return;
        setHtml("");
        setFailed(true);
        setLoading(false);
      });
    return () => {
      live = false;
    };
  }, [bookId, chapter]);

  useEffect(() => {
    if (!bookId) return;
    let live = true;
    void api()
      .then((engine) => engine.highlights(bookId))
      .then((all) => live && setMarks(inChapter(all, chapter)))
      .catch(() => live && setMarks([]));
    return () => {
      live = false;
    };
  }, [bookId, chapter]);

  const mark = useCallback(
    (start: number, end: number, text: string, ink: MarkerInk = "rubric") => {
      if (!bookId || end <= start) return Promise.resolve(null);
      return api()
        .then((engine) =>
          engine.addHighlight({ book_id: bookId, chapter, start, end, text, note: null, ink }),
        )
        .then((made) => {
          setMarks((current) => inChapter([...current, made], chapter));
          return made;
        })
        .catch(() => null);
    },
    [bookId, chapter],
  );

  const annotate = useCallback((id: string, note: string | null) => {
    setMarks((current) => current.map((m) => (m.id === id ? { ...m, note } : m)));
    void api()
      .then((engine) => engine.setNote(id, note))
      .catch(() => undefined);
  }, []);

  /* The wash changes under the reader's hand and then the engine is told, as
   * a note is. Nothing about the passage moves: the engine's own set_ink is an
   * update to that one column. */
  const recolour = useCallback((id: string, ink: MarkerInk) => {
    setMarks((current) => current.map((m) => (m.id === id ? { ...m, ink } : m)));
    void api()
      .then((engine) => engine.setInk(id, ink))
      .catch(() => undefined);
  }, []);

  return { html, marks, loading, failed, mark, annotate, recolour };
}

function inChapter(all: Highlight[], chapter: number): Highlight[] {
  return all.filter((h) => h.chapter === chapter).sort((a, b) => a.start - b.start);
}
