/* One chapter's prose and the reader's marks on it.
 *
 * Marks are kept in reading order so their reference numbers are stable, and
 * they are addressed by character offset into the chapter's visible text — the
 * one coordinate that survives a change of window, face or size. */

import { useCallback, useEffect, useState } from "react";
import { api } from "../lib/ipc";
import type { Highlight, MarkerInk } from "../types";

export interface ChapterState {
  html: string;
  marks: Highlight[];
  loading: boolean;
  failed: boolean;
  mark: (start: number, end: number, text: string) => void;
  annotate: (id: string, note: string | null) => void;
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
      if (!bookId || end <= start) return;
      void api()
        .then((engine) =>
          engine.addHighlight({ book_id: bookId, chapter, start, end, text, note: null, ink }),
        )
        .then((made) => setMarks((current) => inChapter([...current, made], chapter)))
        .catch(() => undefined);
    },
    [bookId, chapter],
  );

  const annotate = useCallback((id: string, note: string | null) => {
    setMarks((current) => current.map((m) => (m.id === id ? { ...m, note } : m)));
    void api()
      .then((engine) => engine.setNote(id, note))
      .catch(() => undefined);
  }, []);

  return { html, marks, loading, failed, mark, annotate };
}

function inChapter(all: Highlight[], chapter: number): Highlight[] {
  return all.filter((h) => h.chapter === chapter).sort((a, b) => a.start - b.start);
}
