/* The ribbon sewn into the head of the book: a place kept, as distinct from a
 * passage marked. */

import { useCallback, useEffect, useRef, useState } from "react";
import { useLang } from "../hooks/useLang";
import { api } from "../lib/ipc";
import type { Bookmark } from "../types";
import "../styles/notes.css";

interface Props {
  bookId: string;
  chapter: number;
  /** Offset of the first character on the page. */
  offset: number;
  /** Characters the page holds. A bookmark inside that span is on this page,
   * so one placed before a reflow still reads as kept. */
  extent: number;
  /** The first words of the page, which is what the kept place is called. */
  label: string;
  /** The whole set, whenever it changes, for a list kept elsewhere. */
  onChange?: (bookmarks: Bookmark[]) => void;
}

export function Ribbon({ bookId, chapter, offset, extent, label, onChange }: Props) {
  const { t } = useLang();
  const [kept, setKept] = useState<Bookmark[]>([]);
  const [busy, setBusy] = useState(false);
  const announce = useRef(onChange);
  announce.current = onChange;

  const publish = useCallback((list: Bookmark[]) => {
    setKept(list);
    announce.current?.(list);
  }, []);

  useEffect(() => {
    let live = true;
    setKept([]);
    void api()
      .then((engine) => engine.bookmarks(bookId))
      .then((list) => live && publish(list))
      .catch(() => undefined);
    return () => {
      live = false;
    };
  }, [bookId, publish]);

  const here = kept.find(
    (b) => b.chapter === chapter && b.offset >= offset && b.offset < offset + Math.max(1, extent),
  );

  const toggle = async () => {
    if (busy) return;
    setBusy(true);
    try {
      const engine = await api();
      if (here) {
        await engine.removeBookmark(here.id);
        publish(kept.filter((b) => b.id !== here.id));
      } else {
        const made = await engine.addBookmark(bookId, chapter, offset, label);
        publish([...kept, made]);
      }
    } catch {
      // The list on screen is left as it was, which is the truth: the mark did
      // not get written. Saying so in an alert would interrupt the reading for
      // something they can simply do again.
    } finally {
      setBusy(false);
    }
  };

  const says = here ? t("ribbon.remove") : t("ribbon.keep");

  return (
    <button
      className="ribbon"
      data-kept={here ? "true" : "false"}
      aria-pressed={Boolean(here)}
      aria-label={says}
      title={says}
      onClick={() => void toggle()}
    >
      <span className="ribbon__band" />
    </button>
  );
}
