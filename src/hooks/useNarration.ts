/* Listening to a book that has already been rendered to audio.
 *
 * This is the other half of reading aloud. `useSpeech` drives the system
 * synthesiser sentence by sentence and has to guess where it has got to;
 * here the whole chapter is a file the engine made earlier, and it arrives
 * with a table of timings — every spoken span, with the characters it came
 * from and the second it begins. Nothing has to be guessed and nothing has to
 * be polled: the element reports its own position, the table is searched, and
 * the span it lands in is the span being spoken.
 *
 * The search is a binary search. A chapter of an ordinary novel is two or
 * three thousand spans and `timeupdate` fires four times a second; walking the
 * table would be four thousand comparisons a second for no reason, and reading
 * the page to find out where the voice is — which is the other way this is
 * usually done — is worse still, because the page is set from the same offsets
 * this table is written in and would be measuring itself.
 *
 * Every position here is a character offset into the chapter's visible text, by
 * the definition core/src/sanitize.rs states once for the whole product:
 * character references resolved, runs of ASCII whitespace collapsed to one
 * space, a block boundary counting as whitespace and an inline one not. That
 * rule is mirrored twice below — over the chapter's HTML, to name the sentence
 * being spoken, and over the reading surface's own nodes, to wash it. Offsets
 * are counted in UTF-16 code units, which is what every other surface in the
 * interface counts in.
 *
 * Three things a listener does that a reader does not, and each of them is a
 * rule here:
 *
 *  - The end of a chapter is not the end of the reading. The audio runs out,
 *    the book moves on, and the next chapter's file picks it up.
 *  - The page follows the voice — until the reader turns a page themselves, at
 *    which point it stops following and waits to be asked again. A page that
 *    snatches itself back is worse than one that never moved.
 *  - A sleep does not cut. It fades over a few seconds, which is the
 *    difference between falling asleep to a book and being woken by it
 *    stopping.
 */

import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { api } from "../lib/ipc";
import type { Timing } from "../types";
import { SPOKEN_HIGHLIGHT, type Sentence, type SpokenRange } from "./useSpeech";

/** Speed as a multiple of the voice's own pace. A rendered voice is already
 * paced properly, so this is a preference rather than a correction, and it
 * stays where the reader put it between sessions. */
const RATE = { min: 0.5, max: 3, step: 0.1 };
const RATE_KEY = "rubric.listening-speed";

/** The minutes a sleep may be set for. */
export const SLEEPS: readonly number[] = [15, 30, 45, 60];

/** How often the sleep is counted down. Short enough that the fade at the end
 * of it is a fade rather than four steps. */
const SLEEP_TICK = 250;
/** The fade at the end of a sleep. A cut wakes people; this does not. */
const FADE = 4_000;

/** Further than this into a sentence, Back repeats it rather than going to the
 * one before. A listener who missed a phrase wants that phrase again. */
const BACK_WINDOW = 1.5;

/** What the reading is to pick up from, once this chapter's audio has arrived.
 * It carries the chapter it was made for: a step into another chapter sets one
 * of these and then moves the book, and the file for the chapter being left
 * must not be seeked and played on the way out. */
type Resume =
  | { chapter: number; kind: "start" }
  | { chapter: number; kind: "end" }
  | { chapter: number; kind: "offset"; offset: number };

/** This chapter's audio and its timings, and which chapter they belong to. */
interface Source {
  chapter: number;
  /** Null when this chapter has not been rendered. */
  url: string | null;
  spans: Timing[];
}

export interface NarrationOptions {
  /** The book in hand, or null while none is open. */
  bookId: string | null;
  chapter: number;
  /** Chapters in the book, so the last one knows to stop. */
  chapters: number;
  /** The chapter's HTML, as the reading surface received it. Read only to name
   * the sentence being spoken; empty while a chapter is loading. */
  html: string;
  /** Move the book to another chapter. Called when the audio runs off the end
   * of this one, and when a step goes past either edge of it. */
  onChapter?: (chapter: number) => void;
  /** Where the voice has got to, so the page can follow it. Not called while
   * the reader has the page. */
  onOffset?: (offset: number) => void;
}

export interface NarrationState {
  /** Whether the engine has answered for the chapter in hand yet. */
  ready: boolean;
  /** This chapter has audio rendered for it. Where it has not, the caller
   * falls back to the live system voice. */
  rendered: boolean;
  /** A reading is under way, whether or not it is paused. */
  listening: boolean;
  paused: boolean;
  /** The span being spoken, and the words in it. This is what the page marks. */
  sentence: Sentence | null;
  /** Speed, as a multiple of the voice's own pace. Pitch is preserved. */
  rate: number;
  /** Whether the page is still following the voice. */
  following: boolean;
  /** Whole minutes before the reading fades out, or null when no sleep is
   * set. */
  sleep: number | null;
  /** Begin at the sentence holding `offset`, or at the top of the chapter. */
  start: (offset?: number) => void;
  pause: () => void;
  resume: () => void;
  stop: () => void;
  /** The reader pointed at a sentence: the voice goes there. It does not begin
   * playing of its own accord. */
  seek: (offset: number) => void;
  /** Whole sentences back or forward, over a chapter edge if need be. */
  step: (sentences: number) => void;
  faster: () => void;
  slower: () => void;
  /** Set the sleep, in minutes, or clear it with null. */
  sleepAfter: (minutes: number | null) => void;
  /** Follow the voice with the page again, and go to it now. */
  follow: () => void;
  /** The reader turned a page by hand: stop following until asked. */
  unfollow: () => void;
}

export function useNarration(options: NarrationOptions): NarrationState {
  const { bookId, chapter, chapters, html, onChapter, onOffset } = options;

  const [audio, setAudio] = useState<HTMLAudioElement | null>(null);
  const [source, setSource] = useState<Source | null>(null);
  const [want, setWant] = useState<Resume | null>(null);
  const [listening, setListening] = useState(false);
  const [paused, setPaused] = useState(false);
  /** Index into the timings, or -1 when the voice is between nothing. */
  const [index, setIndex] = useState(-1);
  const [rate, setRate] = useState(rememberedRate);
  const [following, setFollowing] = useState(true);
  const [sleep, setSleep] = useState<number | null>(null);
  const [sleeping, setSleeping] = useState(false);

  const ready = source !== null && source.chapter === chapter;
  const rendered = ready && source.url !== null;

  /** The chapter's visible text, by the one definition of that phrase the
   * product has. The timings address this string. */
  const plain = useMemo(() => textOf(html), [html]);

  /** Milliseconds left of the sleep. A ref, not state: it changes four times a
   * second and only the whole minute is ever shown. */
  const left = useRef<number | null>(null);

  /** Everything the element's own handlers need to see without being rebuilt
   * every render. */
  const live = useRef({ chapter, chapters, source, listening, paused, onChapter, onOffset });
  live.current = { chapter, chapters, source, listening, paused, onChapter, onOffset };

  /* One element for the life of the hook. It is made in an effect rather than
   * during a render so that a double render does not leave a second one
   * holding a file handle. */
  useEffect(() => {
    if (typeof Audio === "undefined") return;
    const made = new Audio();
    made.preload = "auto";
    setAudio(made);
    return () => {
      made.pause();
      made.removeAttribute("src");
      made.load();
      setAudio(null);
    };
  }, []);

  /* What the element tells us. `timeupdate` is the whole of the position
   * reporting: nothing here reads the page and nothing polls. */
  useEffect(() => {
    if (!audio) return;

    const onPlay = () => {
      setListening(true);
      setPaused(false);
    };
    const onPause = () => setPaused(true);

    const onTime = () => {
      setIndex(indexAt(live.current.source?.spans ?? [], audio.currentTime));
    };

    const onEnded = () => {
      const { chapter: at, chapters: total, onChapter: move } = live.current;
      if (at + 1 < total && move) {
        setWant({ chapter: at + 1, kind: "start" });
        move(at + 1);
        return;
      }
      setListening(false);
      setPaused(false);
      setIndex(-1);
    };

    const onFail = () => {
      setListening(false);
      setPaused(false);
      setIndex(-1);
    };

    audio.addEventListener("play", onPlay);
    audio.addEventListener("pause", onPause);
    audio.addEventListener("timeupdate", onTime);
    audio.addEventListener("seeked", onTime);
    audio.addEventListener("ended", onEnded);
    audio.addEventListener("error", onFail);
    return () => {
      audio.removeEventListener("play", onPlay);
      audio.removeEventListener("pause", onPause);
      audio.removeEventListener("timeupdate", onTime);
      audio.removeEventListener("seeked", onTime);
      audio.removeEventListener("ended", onEnded);
      audio.removeEventListener("error", onFail);
    };
  }, [audio]);

  /* This chapter's audio and its timings. A chapter with no audio answers with
   * a null address rather than an error, and the caller falls back to the live
   * voice; anything that does go wrong is the same answer, because a listener
   * does not need to be told which of the two it was. */
  useEffect(() => {
    if (!bookId) {
      setSource(null);
      return;
    }
    let alive = true;
    void api()
      .then((engine) =>
        Promise.all([engine.audioUrl(bookId, chapter), engine.timings(bookId, chapter)]),
      )
      .then(([url, spans]) => {
        if (!alive) return;
        setSource({ chapter, url, spans: url === null ? [] : spans });
      })
      .catch(() => {
        if (!alive) return;
        setSource({ chapter, url: null, spans: [] });
      });
    return () => {
      alive = false;
    };
  }, [bookId, chapter]);

  /* A chapter arrived that the reading did not ask for: the reader turned to
   * it while listening. Pick up at the top of it, as the live voice does. A
   * step that set its own resume keeps it — that one knows where it wants to
   * land. */
  useEffect(() => {
    if (!live.current.listening || live.current.paused) return;
    setWant((current) => current ?? { chapter, kind: "start" });
  }, [bookId, chapter]);

  useEffect(() => {
    if (!audio) return;
    const url = ready ? source.url : null;
    if (url === null) {
      audio.pause();
      audio.removeAttribute("src");
      audio.load();
      return;
    }
    // `audio.src` reads back absolute; the attribute reads back what was set.
    if (audio.getAttribute("src") !== url) {
      audio.src = url;
      audio.load();
    }
  }, [audio, ready, source]);

  /* Pick the reading up. It waits for the chapter it was made for: a step over
   * a chapter edge sets this and then moves the book, and until the new
   * chapter's file has arrived there is nothing to seek. */
  useEffect(() => {
    if (!audio || !want || !source || source.chapter !== want.chapter) return;
    if (source.url === null) {
      setWant(null);
      setListening(false);
      return;
    }
    const spans = source.spans;
    let alive = true;
    const go = () => {
      if (!alive) return;
      place(audio, spans, want);
      setWant(null);
      audio.volume = 1;
      void audio.play().catch(() => undefined);
    };
    // Seeking a file whose duration is not known yet is ignored, so wait for
    // the metadata when it has not landed.
    if (audio.readyState >= 1) go();
    else audio.addEventListener("loadedmetadata", go, { once: true });
    return () => {
      alive = false;
      audio.removeEventListener("loadedmetadata", go);
    };
  }, [audio, want, source]);

  /* Speed, and the pitch it would otherwise cost. A voice sped up without this
   * is a chipmunk reading a book. */
  useEffect(() => {
    if (!audio) return;
    audio.preservesPitch = true;
    const older = audio as HTMLAudioElement & { webkitPreservesPitch?: boolean };
    if ("webkitPreservesPitch" in older) older.webkitPreservesPitch = true;
    audio.playbackRate = rate;
  }, [audio, rate, source]);

  /* The page follows the voice, unless the reader has the page. Asking to
   * follow again is also what brings the page back, which is why this runs on
   * `following` and not only on the span. */
  useEffect(() => {
    if (!following || index < 0) return;
    const span = source?.spans[index];
    if (span) live.current.onOffset?.(span.start);
  }, [index, following, source]);

  /* The sleep. It counts only while the voice is actually running — a reader
   * who paused to answer the door has not slept — and the last few seconds of
   * it are a fade rather than a stop. */
  useEffect(() => {
    if (!audio || !sleeping) return;
    const timer = window.setInterval(() => {
      if (audio.paused) return;
      const rest = (left.current ?? 0) - SLEEP_TICK;
      if (rest <= 0) {
        left.current = null;
        audio.pause();
        audio.volume = 1;
        setSleeping(false);
        setSleep(null);
        setListening(false);
        setIndex(-1);
        return;
      }
      left.current = rest;
      audio.volume = rest >= FADE ? 1 : Math.max(0, rest / FADE);
      setSleep(Math.ceil(rest / 60_000));
    }, SLEEP_TICK);
    return () => window.clearInterval(timer);
  }, [audio, sleeping]);

  const sleepAfter = useCallback(
    (minutes: number | null) => {
      if (audio) audio.volume = 1;
      if (minutes === null) {
        left.current = null;
        setSleeping(false);
        setSleep(null);
        return;
      }
      const whole = Math.max(1, Math.round(minutes));
      left.current = whole * 60_000;
      setSleep(whole);
      setSleeping(true);
    },
    [audio],
  );

  const start = useCallback(
    (offset = 0) => {
      setListening(true);
      setFollowing(true);
      setWant({ chapter: live.current.chapter, kind: "offset", offset });
    },
    [],
  );

  const pause = useCallback(() => audio?.pause(), [audio]);

  const resume = useCallback(() => {
    if (!audio) return;
    audio.volume = 1;
    void audio.play().catch(() => undefined);
  }, [audio]);

  const stop = useCallback(() => {
    left.current = null;
    setWant(null);
    setSleeping(false);
    setSleep(null);
    setListening(false);
    setPaused(false);
    setIndex(-1);
    if (!audio) return;
    audio.pause();
    audio.volume = 1;
  }, [audio]);

  /** The reader pointed at a sentence. The voice goes there and does not start
   * itself: pointing is not pressing play. */
  const seek = useCallback(
    (offset: number) => {
      const at = live.current.source;
      if (!audio || !at || at.chapter !== live.current.chapter || at.url === null) return;
      if (audio.readyState < 1) {
        setWant({ chapter: at.chapter, kind: "offset", offset });
        return;
      }
      place(audio, at.spans, { chapter: at.chapter, kind: "offset", offset });
      setIndex(indexAt(at.spans, audio.currentTime));
    },
    [audio],
  );

  const step = useCallback(
    (sentences: number) => {
      const at = live.current.source;
      if (!audio || !at || at.chapter !== live.current.chapter) return;
      const spans = at.spans;
      const here = indexAt(spans, audio.currentTime);
      const { chapter: on, chapters: total, onChapter: move } = live.current;

      if (sentences < 0) {
        const span = here >= 0 ? spans[here] : undefined;
        if (span && audio.currentTime - span.at > BACK_WINDOW) {
          audio.currentTime = span.at;
          return;
        }
        const before = spans[here - 1];
        if (before) {
          audio.currentTime = before.at;
          return;
        }
        if (on > 0 && move) {
          setWant({ chapter: on - 1, kind: "end" });
          move(on - 1);
          return;
        }
        audio.currentTime = 0;
        return;
      }

      const after = spans[here + 1];
      if (after) {
        audio.currentTime = after.at;
        return;
      }
      if (on + 1 < total && move) {
        setWant({ chapter: on + 1, kind: "start" });
        move(on + 1);
      }
    },
    [audio],
  );

  const shift = useCallback((delta: number) => {
    setRate((current) => {
      const next = Math.min(RATE.max, Math.max(RATE.min, Math.round((current + delta) * 10) / 10));
      remember(next);
      return next;
    });
  }, []);

  const faster = useCallback(() => shift(RATE.step), [shift]);
  const slower = useCallback(() => shift(-RATE.step), [shift]);

  const follow = useCallback(() => setFollowing(true), []);
  const unfollow = useCallback(() => setFollowing(false), []);

  const sentence = useMemo<Sentence | null>(() => {
    const span = index >= 0 ? source?.spans[index] : undefined;
    if (!span) return null;
    return { start: span.start, end: span.end, text: plain.slice(span.start, span.end) };
  }, [index, source, plain]);

  return {
    ready,
    rendered,
    listening,
    paused,
    sentence,
    rate,
    following,
    sleep,
    start,
    pause,
    resume,
    stop,
    seek,
    step,
    faster,
    slower,
    sleepAfter,
    follow,
    unfollow,
  };
}

/* ---- Searching the timings ---------------------------------------------- */

/** The span being spoken at `seconds`: the last one that has begun.
 *
 * The table is in order and is searched, never walked. A silence between two
 * spans keeps the span before it — the voice is between sentences and the eye
 * should stay where it was, not go out and come back. */
export function indexAt(spans: readonly Timing[], seconds: number): number {
  let low = 0;
  let high = spans.length - 1;
  let found = -1;
  while (low <= high) {
    const middle = (low + high) >> 1;
    const span = spans[middle];
    if (!span) break;
    if (span.at <= seconds) {
      found = middle;
      low = middle + 1;
    } else {
      high = middle - 1;
    }
  }
  return found;
}

/** The span holding a character offset: the last one that begins at or before
 * it, which is the sentence the reader pointed at. */
export function indexFor(spans: readonly Timing[], offset: number): number {
  let low = 0;
  let high = spans.length - 1;
  let found = -1;
  while (low <= high) {
    const middle = (low + high) >> 1;
    const span = spans[middle];
    if (!span) break;
    if (span.start <= offset) {
      found = middle;
      low = middle + 1;
    } else {
      high = middle - 1;
    }
  }
  return found < 0 && spans.length > 0 ? 0 : found;
}

function place(audio: HTMLAudioElement, spans: readonly Timing[], where: Resume): void {
  let seconds = 0;
  if (where.kind === "end") {
    const last = spans.length > 0 ? spans[spans.length - 1] : undefined;
    seconds = last ? last.at : audio.duration - 1;
  } else if (where.kind === "offset") {
    const at = indexFor(spans, where.offset);
    seconds = at >= 0 ? (spans[at]?.at ?? 0) : 0;
  }
  audio.currentTime = Number.isFinite(seconds) ? Math.max(0, seconds) : 0;
}

/* ---- Speed, remembered --------------------------------------------------- */

function rememberedRate(): number {
  try {
    const kept = Number(window.localStorage.getItem(RATE_KEY));
    if (Number.isFinite(kept) && kept >= RATE.min && kept <= RATE.max) return kept;
  } catch {
    // A webview with no storage. The speed is simply 1 again next time.
  }
  return 1;
}

function remember(rate: number): void {
  try {
    window.localStorage.setItem(RATE_KEY, String(rate));
  } catch {
    // Nothing to do, and nothing a listener needs to be told about.
  }
}

/* ---- The chapter's visible text ------------------------------------------ */

/* core/src/sanitize.rs::text_of states the rule once for the whole product and
 * this is that rule, in the interface's terms: character references resolved
 * (the parser does it), runs of ASCII whitespace collapsed to a single space, a
 * block boundary counting as whitespace and an inline one not, no space at
 * either end. U+00A0 is a character and not whitespace, which is why the test
 * below is an explicit set and not \s — \s would eat it. */

const BLOCK = new Set([
  "ADDRESS", "ARTICLE", "ASIDE", "BLOCKQUOTE", "BR", "CAPTION", "COL", "COLGROUP", "DD",
  "DETAILS", "DIV", "DL", "DT", "FIGCAPTION", "FIGURE", "FOOTER", "FORM", "H1", "H2", "H3",
  "H4", "H5", "H6", "HEADER", "HR", "LI", "MAIN", "NAV", "OL", "P", "PRE", "SECTION",
  "SUMMARY", "TABLE", "TBODY", "TD", "TFOOT", "TH", "THEAD", "TR",
]);

/** Elements whose contents are not the book's text at all. */
const DROPPED = new Set([
  "SCRIPT", "STYLE", "HEAD", "TITLE", "TEMPLATE", "NOSCRIPT", "SVG", "MATH", "CANVAS",
  "SELECT", "TEXTAREA", "BUTTON",
]);

const SPACE = new Set([" ", "\t", "\n", "\r", "\f"]);

interface Build {
  text: string;
  pending: boolean;
}

/** The chapter's visible text. Parsed into an inert document, so nothing in it
 * loads or runs. */
export function textOf(html: string): string {
  if (!html || typeof document === "undefined") return "";
  try {
    const inert = document.implementation.createHTMLDocument("");
    inert.body.innerHTML = html;
    const build: Build = { text: "", pending: false };
    gather(inert.body, build);
    return build.text;
  } catch {
    return "";
  }
}

function gather(node: Node, build: Build): void {
  for (let child = node.firstChild; child; child = child.nextSibling) {
    if (child.nodeType === Node.TEXT_NODE) {
      const data = (child as Text).data;
      for (let i = 0; i < data.length; i++) {
        const ch = data[i] ?? "";
        if (SPACE.has(ch)) {
          if (build.text.length > 0) build.pending = true;
          continue;
        }
        if (build.pending && build.text.length > 0) build.text += " ";
        build.pending = false;
        build.text += ch;
      }
      continue;
    }
    if (child.nodeType !== Node.ELEMENT_NODE) continue;
    const element = child as Element;
    const tag = element.tagName.toUpperCase();
    if (DROPPED.has(tag)) {
      build.pending = true;
      continue;
    }
    if (BLOCK.has(tag)) build.pending = true;
    gather(element, build);
    if (BLOCK.has(tag)) build.pending = true;
  }
}

/* ---- Marking the sentence on the page ------------------------------------ */

/** Wash the span being spoken over the text, or clear it when there is none.
 *
 * The wash is ink at low opacity and it is never the vermilion: the vermilion
 * is the reader's own hand, and a machine reading aloud made no mark. DESIGN §3.
 *
 * It is painted through the CSS Custom Highlight API, which touches no nodes.
 * Wrapping the sentence in an element would split text nodes under the
 * paginator's feet, move every offset the page is measured in, and reflow the
 * column several times a second. It uses the same registry entry as the live
 * voice's wash, so the two can never mark the page at once. Where the engine
 * has no highlight registry the text is left unmarked and the voice still
 * reads. */
export function markNarrated(root: HTMLElement | null, range: SpokenRange | null): void {
  if (typeof CSS === "undefined" || typeof CSS.highlights === "undefined") return;
  if (typeof Highlight === "undefined") return;
  if (!root || !range || range.end <= range.start) {
    CSS.highlights.delete(SPOKEN_HIGHLIGHT);
    return;
  }
  const span = spanOf(root, range);
  if (!span) {
    CSS.highlights.delete(SPOKEN_HIGHLIGHT);
    return;
  }
  CSS.highlights.set(SPOKEN_HIGHLIGHT, new Highlight(span));
}

interface Trace {
  at: number;
  pending: boolean;
  from: number;
  to: number;
  range: Range;
  opened: boolean;
  closed: boolean;
  /** The last position a real character was emitted from, for a range that has
   * to end on a space the collapse invented. */
  last: { node: Text; at: number } | null;
}

/** A DOM range over the offsets the timings are written in.
 *
 * The same collapse `textOf` performs, replayed over the live nodes: the
 * mapping has to be the engine's, not the DOM's own, or the wash lands a few
 * characters out on every paragraph in the chapter. Reference marks the
 * interface added are stepped over — they are not part of the book's text. */
function spanOf(root: HTMLElement, range: SpokenRange): Range | null {
  if (typeof document === "undefined") return null;
  const trace: Trace = {
    at: 0,
    pending: false,
    from: range.start,
    to: range.end,
    range: document.createRange(),
    opened: false,
    closed: false,
    last: null,
  };
  walk(root, trace);
  if (!trace.opened) return null;
  if (!trace.closed) {
    if (!trace.last) return null;
    trace.range.setEnd(trace.last.node, trace.last.at);
  }
  return trace.range;
}

function walk(node: Node, trace: Trace): void {
  for (let child = node.firstChild; child && !trace.closed; child = child.nextSibling) {
    if (child.nodeType === Node.TEXT_NODE) {
      walkText(child as Text, trace);
      continue;
    }
    if (child.nodeType !== Node.ELEMENT_NODE) continue;
    const element = child as Element;
    const tag = element.tagName.toUpperCase();
    const added = element instanceof HTMLElement && element.dataset.ref !== undefined;
    if (DROPPED.has(tag) || added) {
      trace.pending = true;
      continue;
    }
    if (BLOCK.has(tag)) trace.pending = true;
    walk(element, trace);
    if (BLOCK.has(tag)) trace.pending = true;
  }
}

function walkText(node: Text, trace: Trace): void {
  const data = node.data;
  for (let i = 0; i < data.length && !trace.closed; i++) {
    const ch = data[i] ?? "";
    if (SPACE.has(ch)) {
      if (trace.at > 0) trace.pending = true;
      continue;
    }
    // The space the collapse puts between two blocks belongs to no node. A
    // range that would begin on it begins at the character after it, and one
    // that would end on it ends after the character before it.
    if (trace.pending && trace.at > 0) {
      trace.at += 1;
      trace.pending = false;
      if (trace.opened && trace.at >= trace.to && trace.last) {
        trace.range.setEnd(trace.last.node, trace.last.at);
        trace.closed = true;
        return;
      }
    }
    trace.pending = false;
    if (!trace.opened && trace.at >= trace.from) {
      trace.range.setStart(node, i);
      trace.opened = true;
    }
    trace.at += 1;
    trace.last = { node, at: i + 1 };
    if (trace.opened && trace.at >= trace.to) {
      trace.range.setEnd(node, i + 1);
      trace.closed = true;
      return;
    }
  }
}
