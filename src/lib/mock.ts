/* A fixture-backed stand-in for the engine, used when the interface runs in a
 * plain browser instead of the desktop shell.
 *
 * This exists so the reading page can be developed, reviewed and screenshotted
 * on any machine, including one that cannot build a macOS application. It is
 * not a second implementation of anything: it serves canned prose and keeps
 * state in memory for the length of a session. */

import aliceRaw from "../../core/tests/fixtures/alice.txt?raw";
import { ALICE_COVER, ONEGIN_COVER } from "./covers";
import type { Api } from "./ipc";
import type {
  Bookmark,
  BookManifest,
  BookSummary,
  Highlight,
  Progress,
  SearchHit,
  Settings,
} from "../types";
import { DEFAULT_SETTINGS } from "../types";

const PUSHKIN = `Мой дядя самых честных правил,
Когда не в шутку занемог,
Он уважать себя заставил
И лучше выдумать не мог.

Так думал молодой повеса, летя в пыли на почтовых, всевышней волею Зевеса
наследник всех своих родных. Друзья Людмилы и Руслана! С героем моего романа
без предисловий, сей же час позвольте познакомить вас.`;

function paragraphsToHtml(text: string): string {
  return text
    .split(/\n\s*\n/)
    .map((p) => p.trim().replace(/\s*\n\s*/g, " "))
    .filter(Boolean)
    .map((p) => `<p>${emphasise(escapeHtml(p))}</p>`)
    .join("\n");
}

/** Plain-text emphasis, as core/src/formats/txt.rs resolves it. Without this
 * the fixture shows Gutenberg's bare _underscores_ and misrepresents the
 * engine. */
function emphasise(s: string): string {
  return s.replace(/_([^_\n]{1,120})_/g, "<em>$1</em>");
}

function escapeHtml(s: string): string {
  return s.replace(/&/g, "&amp;").replace(/</g, "&lt;").replace(/>/g, "&gt;");
}

/** Split the Gutenberg text on its chapter headings. */
function aliceChapters(): { title: string; html: string }[] {
  const body = aliceRaw
    .replace(/^[\s\S]*?\*\*\* START OF[^\n]*\n/, "")
    .replace(/\*\*\* END OF[\s\S]*$/, "");
  const parts = body.split(/\nCHAPTER\s+([IVXL]+)\.\s*\n\s*([^\n]+)\n/);
  const chapters: { title: string; html: string }[] = [];
  for (let i = 1; i + 2 < parts.length; i += 3) {
    chapters.push({
      title: `${parts[i + 1]}`.trim(),
      html: paragraphsToHtml(parts[i + 2] ?? ""),
    });
  }
  return chapters.length ? chapters : [{ title: "Alice", html: paragraphsToHtml(body) }];
}

export function mockApi(): Api {
  const chapters = [
    ...aliceChapters(),
    { title: "Евгений Онегин", html: paragraphsToHtml(PUSHKIN) },
  ];

  const summary: BookSummary = {
    id: "alice",
    title: "Alice's Adventures in Wonderland",
    authors: ["Lewis Carroll"],
    format: "epub",
    language: "en",
    chapter_count: chapters.length,
    char_count: chapters.reduce((n, c) => n + c.html.length, 0),
    added_at: 1_754_000_000,
    source: "gutenberg.org/ebooks/11",
    has_cover: true,
    progress: { chapter: 2, offset: 400, percent: 0.21, updated_at: 1_754_090_000 },
  };

  const second: BookSummary = {
    ...summary,
    id: "onegin",
    title: "Евгений Онегин",
    authors: ["Александр Пушкин"],
    format: "fb2",
    language: "ru",
    chapter_count: 8,
    char_count: 190_000,
    added_at: 1_753_000_000,
    source: "onegin.fb2",
    progress: null,
  };

  const books = [summary, second];
  const highlights: Highlight[] = [
    {
      id: "h1",
      book_id: "alice",
      chapter: 0,
      start: 0,
      end: 64,
      text: "Alice was beginning to get very tired of sitting by her sister",
      note: "The whole book is in this sentence.",
      ink: "rubric",
      created_at: 1_754_100_000,
    },
  ];
  const bookmarks: Bookmark[] = [];
  let settings: Settings = { ...DEFAULT_SETTINGS };

  const notFound = (id: string) => Promise.reject(new Error(`no book ${id}`));

  return {
    libraryList: async () => books,
    importUrl: async (url) => ({ ...second, id: "imported", source: url }),
    importPath: async (path) => ({ ...second, id: "imported", source: path }),
    importViaPanel: async () => [],
    removeBook: async () => undefined,
    openBook: async (id) => {
      if (!books.some((b) => b.id === id)) return notFound(id);
      const manifest: BookManifest = {
        id,
        meta: {
          title: books.find((b) => b.id === id)!.title,
          authors: books.find((b) => b.id === id)!.authors,
          language: books.find((b) => b.id === id)!.language,
          publisher: null,
          description:
          "Down a rabbit-hole and into a country where nothing keeps its size, its manners, or its mind.",
          published: "1865",
          identifier: null,
        },
        format: "epub",
        toc: chapters.map((c, i) => ({
          title: c.title,
          chapter: i,
          anchor: null,
          children: [],
        })),
        chapter_lengths: chapters.map((c) => c.html.length),
        chapter_titles: chapters.map((c) => c.title),
        progress: books.find((b) => b.id === id)?.progress ?? null,
      };
      return manifest;
    },
    chapterHtml: async (_id, index) => chapters[index]?.html ?? "",
    coverUrl: async (id) => (id === "onegin" ? ONEGIN_COVER : ALICE_COVER),
    setProgress: async (_id: string, _progress: Progress) => undefined,
    highlights: async (bookId) => highlights.filter((h) => h.book_id === bookId),
    addHighlight: async (h) => {
      const made: Highlight = {
        ...h,
        id: `h${highlights.length + 1}`,
        created_at: Date.now() / 1000,
      };
      highlights.push(made);
      return made;
    },
    setNote: async () => undefined,
    removeHighlight: async () => undefined,
    search: async (query, bookId): Promise<SearchHit[]> => {
      const needle = query.toLowerCase();
      if (!needle) return [];
      return chapters.flatMap((c, i) => {
        const text = c.html.replace(/<[^>]+>/g, "");
        const at = text.toLowerCase().indexOf(needle);
        if (at < 0) return [];
        return [
          {
            book_id: bookId ?? "alice",
            book_title: summary.title,
            chapter: i,
            chapter_title: c.title,
            excerpt:
              text.slice(Math.max(0, at - 60), at) +
              "" +
              text.slice(at, at + needle.length) +
              "" +
              text.slice(at + needle.length, at + needle.length + 60),
          },
        ];
      });
    },
    settings: async () => settings,
    setSettings: async (next) => {
      settings = next;
    },
    document: async () => null,
    bookmarks: async (bookId) => bookmarks.filter((b) => b.book_id === bookId),
    addBookmark: async (bookId, chapter, offset, label) => {
      const made: Bookmark = {
        id: `b${bookmarks.length + 1}`,
        book_id: bookId,
        chapter,
        offset,
        label,
        created_at: 1_754_100_000,
      };
      bookmarks.push(made);
      return made;
    },
    removeBookmark: async (id) => {
      const at = bookmarks.findIndex((b) => b.id === id);
      if (at >= 0) bookmarks.splice(at, 1);
    },
    readingLog: async () => ({
      days: Array.from({ length: 21 }, (_, i) => ({
        day: 20_300 + i,
        minutes: [0, 12, 41, 8, 0, 63, 25][i % 7] ?? 0,
      })),
      total_minutes: 1_284,
      books_started: 6,
      books_finished: 2,
      streak: 4,
    }),
    logReading: async () => undefined,
    catalogue: async (url) => ({
      title: "Standard Ebooks",
      url,
      search: `${url}?query=`,
      entries: [
        {
          kind: "book" as const,
          title: "The Time Machine",
          authors: ["H. G. Wells"],
          summary: "A scientist travels to the year 802,701.",
          href: "https://example.invalid/time-machine.epub",
          format: "epub" as const,
        },
        {
          kind: "catalogue" as const,
          title: "By author",
          authors: [],
          summary: null,
          href: "https://example.invalid/authors",
          format: null,
        },
      ],
      next: null,
    }),
    catalogueSearch: async (url, query) => ({
      title: `Search for ${query}`,
      url,
      search: null,
      entries: [],
      next: null,
    }),
    lookUp: async () => undefined,
    voices: async () => [
      {
        id: "system",
        name: "The system voice",
        languages: ["en", "ru"],
        kind: "system" as const,
        note: "on this Mac, at no cost",
        download: null,
      },
      {
        id: "kokoro-en",
        name: "Kokoro",
        languages: ["en"],
        kind: "neural" as const,
        note: "runs on this Mac once fetched",
        download: { bytes: 86_000_000, installed: false },
      },
    ],
    installVoice: async () => undefined,
    narrate: async () => undefined,
    // The first book is narrated and the second is not, so both states of the
    // studio and of a library row can be seen without a Mac.
    narrationStatus: async (bookId) =>
      bookId === "alice"
        ? {
            book_id: bookId,
            state: "ready" as const,
            done: chapters.length,
            total: chapters.length,
            seconds: 3_650,
            voice: "kokoro-en",
            message: null,
          }
        : {
            book_id: bookId,
            state: "none" as const,
            done: 0,
            total: 8,
            seconds: 0,
            voice: null,
            message: null,
          },
    cancelNarration: async () => undefined,
    clearNarration: async () => undefined,
    audioUrl: async () => null,
    timings: async () => [],
    exportAudiobook: async () => "/dev/null",
    setSecret: async () => undefined,
    hasSecret: async () => false,
    setInk: async (id, ink) => {
      const found = highlights.find((h) => h.id === id);
      if (found) found.ink = ink;
    },
    translate: async (text, to) => ({
      original: text,
      from: "en",
      to,
      text: `[${to}] ${text}`,
      service: "the fixture, which does not translate",
    }),
  };
}
