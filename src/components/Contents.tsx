/* The contents, standing permanently along the leading edge of the book.
 *
 * A book's contents page, not a sidebar: the cover at the head with the title
 * and the author under it, then the chapters in the reading face at index
 * size, each with its folio and a leader of dots between. Where the book nests
 * its parts, the contents nest with it. There are no disclosure arrows and no
 * icons — DESIGN §5b, §9.
 *
 * Each chapter is a Row from components/ui.tsx: the whole width of the column
 * is one target and it fills under the pointer, which is what DESIGN §6b asks
 * of a line that leads somewhere. It is still set as a contents page — the
 * reading face, the leader of dots, the folio in furniture figures at the
 * trailing edge — because a Row is a shape, not a look; what it brings is that
 * the reader can see where the line begins and ends before they press it. The
 * places kept below the chapters are the same.
 *
 * One thing here is vermilion: the chapter in hand. That is where the reader
 * is, which is a trace of the reader and the only thing on this page the
 * accent is allowed to mark — DESIGN §3.
 *
 * Under the chapters are the places kept, as their own short list: the first
 * words of the page a ribbon was laid in, and its folio.
 *
 * The element is a column of its own width with a hairline down its inner
 * edge, meant to be placed first on the reading page. It scrolls by itself,
 * keeps the chapter in hand in view, and never takes the focus off the page —
 * the reader's hands stay where the words are. `settings.contents` decides
 * whether it is drawn; the word that toggles it is at the foot of the page. */

import { useEffect, useMemo, useRef, useState } from "react";
import { useShell } from "../App";
import { useLang } from "../hooks/useLang";
import { api } from "../lib/ipc";
import { jumpTo } from "../lib/jump";
import type { BookManifest, Bookmark, TocEntry } from "../types";
import { Row } from "./ui";
import "../styles/contents.css";

/** Characters a page of a reflowed book holds, near enough to reckon a folio
 * from. Nothing in an EPUB has a fixed number of pages; the contents still
 * owes the reader a number to aim at, and a page whose reckoning only ever
 * grows down the column is honest about what it is. A page that knows better —
 * one that has laid the book out — passes its own folios instead. */
const CHARS_PER_PAGE = 1_800;

/** One line of the contents. */
interface Line {
  /** Its place in the tree, which is stable across renders. */
  key: string;
  title: string;
  chapter: number;
  children: Line[];
}

export interface ContentsProps {
  /** The book in hand, for the cover and the places kept. */
  bookId: string;
  /** The book as the engine describes it. Null while it is being opened: the
   * column is still drawn, so nothing on the page moves when it arrives. */
  manifest: BookManifest | null;
  /** The chapter the reader is in. */
  chapter: number;
  /** Folios by chapter, when the page has laid the book out and knows them.
   * Without them they are reckoned from the manifest's chapter lengths. */
  folios?: readonly number[];
  /** Places kept. Fetched from the engine when the page does not hold them. */
  bookmarks?: readonly Bookmark[];
  /** A cover already in hand. Undefined means ask the engine for one; null
   * means the book has none. */
  cover?: string | null;
  /** Drawn, or put away. Defaults to `settings.contents`. */
  shown?: boolean;
  /** Follow a line. Without one the open reading page is asked directly. */
  onGo?: (chapter: number, offset: number) => void;
}

export function Contents({
  bookId,
  manifest,
  chapter,
  folios,
  bookmarks,
  cover,
  shown,
  onGo,
}: ContentsProps) {
  const { settings } = useShell();
  const words = useLang();
  const { t } = words;
  const column = useRef<HTMLElement | null>(null);
  const [kept, setKept] = useState<Bookmark[]>([]);
  const [fetched, setFetched] = useState<string | null>(null);

  const drawn = shown ?? settings.contents;
  const held = bookmarks !== undefined;

  useEffect(() => {
    if (held) return;
    let live = true;
    setKept([]);
    void api()
      .then((engine) => engine.bookmarks(bookId))
      .then((list) => {
        if (live) setKept(list);
      })
      .catch(() => undefined);
    return () => {
      live = false;
    };
  }, [bookId, held]);

  useEffect(() => {
    if (cover !== undefined) return;
    let live = true;
    setFetched(null);
    void api()
      .then((engine) => engine.coverUrl(bookId))
      .then((url) => {
        if (live) setFetched(url);
      })
      .catch(() => undefined);
    return () => {
      live = false;
    };
  }, [bookId, cover]);

  const titles = manifest?.chapter_titles;

  /** What a chapter is called, wherever the name has to come from. */
  const nameOf = useMemo(() => {
    return (at: number, given?: string): string => {
      const own = given?.trim();
      if (own) return own;
      const listed = titles?.[at]?.trim();
      if (listed) return listed;
      return t("book.chapterNumber", { number: at + 1 });
    };
  }, [titles, t]);

  /** The book's own contents, nested as the book nests them. A book that names
   * no parts still has chapters, and they are set here in their order. */
  const tree = useMemo<Line[]>(() => {
    if (!manifest) return [];
    const build = (entries: readonly TocEntry[], prefix: string): Line[] =>
      entries.map((entry, at) => {
        const key = prefix === "" ? `${at}` : `${prefix}.${at}`;
        return {
          key,
          title: nameOf(entry.chapter, entry.title),
          chapter: entry.chapter,
          children: build(entry.children, key),
        };
      });
    if (manifest.toc.length > 0) return build(manifest.toc, "");
    return manifest.chapter_lengths.map((_length, at) => ({
      key: `${at}`,
      title: nameOf(at),
      chapter: at,
      children: [],
    }));
  }, [manifest, nameOf]);

  /** The line the reader is on: the one that names this chapter, or failing
   * that the part it falls inside. Only one line is ever marked. */
  const here = useMemo<string | null>(() => {
    const flat = (list: Line[]): Line[] => list.flatMap((line) => [line, ...flat(line.children)]);
    let named: string | null = null;
    let containing: string | null = null;
    for (const line of flat(tree)) {
      if (line.chapter === chapter) named = line.key;
      else if (line.chapter < chapter) containing = line.key;
    }
    return named ?? containing;
  }, [tree, chapter]);

  const folioAt = useMemo<(at: number) => number | null>(() => {
    if (folios) return (at) => folios[at] ?? null;
    const lengths = manifest?.chapter_lengths ?? [];
    if (lengths.length === 0) return () => null;
    const pages: number[] = [];
    let before = 0;
    for (const length of lengths) {
      pages.push(Math.floor(before / CHARS_PER_PAGE) + 1);
      before += length;
    }
    return (at) => pages[at] ?? null;
  }, [folios, manifest]);

  const places = useMemo(() => {
    const list = [...(bookmarks ?? kept)];
    return list.sort((a, b) => a.chapter - b.chapter || a.offset - b.offset);
  }, [bookmarks, kept]);

  // The chapter in hand is kept in view, by moving this column alone and by as
  // little as will do it. Nothing is focused and nothing is animated: the
  // reader is reading, and a contents that scrolled smoothly under them would
  // be a fourth animation. DESIGN §7.
  useEffect(() => {
    if (!drawn) return;
    const root = column.current;
    const line = root?.querySelector<HTMLElement>("[data-selected]");
    if (!root || !line) return;
    const top = line.offsetTop;
    const foot = top + line.offsetHeight;
    if (top < root.scrollTop) root.scrollTop = top;
    else if (foot > root.scrollTop + root.clientHeight) root.scrollTop = foot - root.clientHeight;
  }, [drawn, here, tree]);

  if (!drawn) return null;

  const go = (at: number, offset: number) => {
    if (onGo) onGo(at, offset);
    else jumpTo({ bookId, chapter: at, offset });
  };

  const board = cover !== undefined ? cover : fetched;
  const title = manifest?.meta.title ?? "";
  const authors = manifest?.meta.authors ?? [];

  /** The name and the leader that runs from it to the folio. The leader is the
   * contents page's own furniture and it is drawn inside the row's title, so
   * the row keeps one shape and the dots still end where the folio begins. */
  const named = (title: string, leader: boolean) => (
    <>
      <span className="contents__name">{title}</span>
      {leader && <span className="contents__leader" aria-hidden="true" />}
    </>
  );

  const draw = (list: Line[], depth: number) => (
    <ol className="contents__list" data-depth={depth}>
      {list.map((line) => {
        const folio = folioAt(line.chapter);
        return (
          <li className="contents__item" key={line.key}>
            <Row
              className="contents__row"
              label={line.title}
              title={named(line.title, folio !== null)}
              value={folio === null ? undefined : words.number(folio)}
              selected={line.key === here}
              onSelect={() => go(line.chapter, 0)}
            />
            {line.children.length > 0 && draw(line.children, depth + 1)}
          </li>
        );
      })}
    </ol>
  );

  return (
    <nav className="contents" aria-label={t("contents.name")} ref={column}>
      <div className="contents__head">
        {board && (
          <img className="contents__cover" src={board} alt="" draggable={false} />
        )}
        <span className="contents__title">{title}</span>
        {authors.length > 0 && <span className="contents__author">{authors.join(", ")}</span>}
      </div>

      {tree.length > 0 ? (
        draw(tree, 0)
      ) : (
        <p className="contents__none">{t("contents.none")}</p>
      )}

      {places.length > 0 && (
        <div className="contents__kept">
          <span className="furniture contents__heading">{t("contents.placesKept")}</span>
          <ol className="contents__list">
            {places.map((place) => {
              const start = folioAt(place.chapter);
              const folio =
                start === null ? null : start + Math.floor(place.offset / CHARS_PER_PAGE);
              const said = place.label.trim() || nameOf(place.chapter);
              return (
                <li className="contents__item" key={place.id}>
                  <Row
                    className="contents__row contents__row--place"
                    label={said}
                    title={named(said, folio !== null)}
                    value={folio === null ? undefined : words.number(folio)}
                    onSelect={() => go(place.chapter, place.offset)}
                  />
                </li>
              );
            })}
          </ol>
        </div>
      )}
    </nav>
  );
}
