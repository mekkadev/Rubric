/* Reading the book aloud, in the system's own voices.
 *
 * WKWebView carries macOS speech synthesis, so every voice the reader has
 * downloaded — including the good ones — is available with no dependency and
 * nothing sent over the network.
 *
 * The chapter is spoken one sentence at a time, not one paragraph at a time. A
 * paragraph-long utterance cannot be paused anywhere useful, its boundary
 * events arrive too coarsely to mark anything, and a change of pace has to
 * restart the whole of it.
 *
 * Every position is a character offset into the chapter's visible text — the
 * concatenation of its text nodes in document order, which is the coordinate
 * the paginator and the reader's marks already use. The text is read out of an
 * inert copy of the same HTML the reading surface was given, by the same rule
 * Paginator.buildMap follows, so the range reported here addresses the page
 * exactly and can be washed in ink as it is spoken.
 */

import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import type { Settings } from "../types";

/** A span of the chapter's visible text. */
export interface SpokenRange {
  start: number;
  end: number;
}

export interface Sentence extends SpokenRange {
  /** The chapter's own characters, unaltered, so `charIndex` from a boundary
   * event becomes an offset by addition. */
  text: string;
}

export interface SpeechOptions {
  /** The chapter's HTML, as the reading surface received it. Empty while a
   * chapter is loading: the voice waits rather than reading the old one
   * again. */
  html: string;
  chapter: number;
  /** Chapters in the book, so the last one knows to stop. */
  chapters: number;
  /** The book's language, from the manifest. Decides the voice when the reader
   * has not chosen one. */
  language: string | null;
  settings: Settings;
  /** Move the book to another chapter. Called when the voice runs off the end
   * of this one; the next chapter's HTML arriving is what resumes it. */
  onChapter?: (chapter: number) => void;
  /** Where the voice has got to, so the page can follow it. */
  onOffset?: (offset: number) => void;
  /** A changed pace, to be written back to the settings. */
  onRate?: (wordsPerMinute: number) => void;
}

export interface SpeechState {
  /** Whether this machine has a synthesiser at all. */
  available: boolean;
  /** Running, whether or not it is paused. */
  speaking: boolean;
  paused: boolean;
  /** The sentence being spoken. This is what the page marks. */
  sentence: Sentence | null;
  /** The word within it, when the voice reports its boundaries. Some voices
   * never do, which is why the sentence is the thing marked. */
  word: SpokenRange | null;
  /** The voice actually in use, or null when the system picks. */
  voice: SpeechSynthesisVoice | null;
  /** Words a minute currently asked for. */
  rate: number;
  /** Begin at the sentence holding `offset`, or at the top of the chapter. */
  start: (offset?: number) => void;
  pause: () => void;
  resume: () => void;
  stop: () => void;
  faster: () => void;
  slower: () => void;
}

/* An utterance's `rate` is a multiple of the voice's own pace, and every macOS
 * voice speaks at about this many words a minute at 1. Settings holds the pace
 * in words a minute because that is a figure a reader can judge. */
const PLAIN_RATE = 200;
const RATE = { min: 120, max: 320, step: 10 };

/** Past this many characters a sentence is cut at a lesser mark: an utterance
 * this long pauses badly and reports its boundaries late. */
const LONGEST = 360;

/** Chapters with no prose in them — a plate, a divider — are stepped over, but
 * not forever: a book of nothing but plates would loop. */
const EMPTY_LIMIT = 12;

/** Name of the CSS custom highlight the wash is painted with. Styled in
 * src/styles/speech.css. */
export const SPOKEN_HIGHLIGHT = "rubric-speech";

function synthesis(): SpeechSynthesis | null {
  if (typeof window === "undefined" || !("speechSynthesis" in window)) return null;
  return window.speechSynthesis;
}

/** The voices the system has, once it has got round to listing them.
 *
 * `getVoices()` is empty until the engine has loaded the list and fires
 * `voiceschanged`. The event is not guaranteed to arrive, so the list is also
 * re-read a few times before giving up. */
export function useVoices(): SpeechSynthesisVoice[] {
  const [voices, setVoices] = useState<SpeechSynthesisVoice[]>([]);

  useEffect(() => {
    const synth = synthesis();
    if (!synth) return;
    let live = true;
    let tries = 0;
    let timer = 0;
    const read = () => {
      if (!live) return;
      const list = synth.getVoices();
      if (list.length > 0) {
        setVoices(list);
        return;
      }
      if (tries++ >= 16) return;
      timer = window.setTimeout(read, 250);
    };
    read();
    synth.addEventListener("voiceschanged", read);
    return () => {
      live = false;
      window.clearTimeout(timer);
      synth.removeEventListener("voiceschanged", read);
    };
  }, []);

  return voices;
}

/** The voice for a book: the reader's own choice, unless the book is in a
 * language that choice cannot speak and the system has one that can. A Russian
 * book read in an English voice is not a reading. */
export function pickVoice(
  voices: readonly SpeechSynthesisVoice[],
  chosen: string | null,
  language: string | null,
): SpeechSynthesisVoice | null {
  if (voices.length === 0) return null;
  const wanted = primary(language);
  const picked =
    (chosen && voices.find((voice) => voice.voiceURI === chosen)) ||
    (chosen && voices.find((voice) => voice.name === chosen)) ||
    null;
  if (picked && (!wanted || primary(picked.lang) === wanted)) return picked;

  if (!wanted) return picked;
  const fit = voices.filter((voice) => primary(voice.lang) === wanted);
  if (fit.length === 0) return picked;
  const tag = tidy(language);
  let best = fit[0] ?? null;
  let bestScore = -1;
  for (const voice of fit) {
    // A voice for the book's own region first, then the system's default, then
    // one held on the machine rather than fetched from a server.
    const score =
      (tidy(voice.lang) === tag ? 4 : 0) + (voice.default ? 2 : 0) + (voice.localService ? 1 : 0);
    if (score > bestScore) {
      best = voice;
      bestScore = score;
    }
  }
  return best;
}

function tidy(tag: string | null): string {
  return (tag ?? "").toLowerCase().replace("_", "-");
}

function primary(tag: string | null): string {
  return tidy(tag).split("-")[0] ?? "";
}

export function useSpeech(options: SpeechOptions): SpeechState {
  const { html, chapter, chapters, language, settings, onChapter, onOffset, onRate } = options;
  const voices = useVoices();
  const voice = useMemo(
    () => pickVoice(voices, settings.speechVoice, language),
    [voices, settings.speechVoice, language],
  );

  const [speaking, setSpeaking] = useState(false);
  const [paused, setPaused] = useState(false);
  const [sentence, setSentence] = useState<Sentence | null>(null);
  const [word, setWord] = useState<SpokenRange | null>(null);

  const units = useMemo(() => sentencesOf(html), [html]);

  /** Everything the speaking machinery reads and none of what it is rebuilt
   * for: an utterance in flight must see the current chapter and voice without
   * the callbacks around it changing identity every render. */
  const live = useRef({ html, units, chapter, chapters, language, voice, settings, onChapter, onOffset });
  live.current = { html, units, chapter, chapters, language, voice, settings, onChapter, onOffset };

  /** `generation` invalidates the handlers of an utterance that has been
   * cancelled: cancel() delivers `end` or `error` to it on the way out, and
   * that must not chain into the next sentence. */
  const run = useRef({ generation: 0, index: 0, running: false, paused: false });
  // WebKit collects an utterance nothing else holds, mid-sentence.
  const held = useRef<SpeechSynthesisUtterance | null>(null);
  const timer = useRef(0);
  /** The chapter text being worked through, so text arriving for a chapter the
   * voice has already begun does not start it over. */
  const begun = useRef<string | null>(null);
  /** Consecutive chapters with no prose in them, stepped over. */
  const empty = useRef(0);

  const halt = useCallback(() => {
    run.current.running = false;
    run.current.paused = false;
    run.current.generation++;
    window.clearTimeout(timer.current);
    held.current = null;
    synthesis()?.cancel();
  }, []);

  const clear = useCallback(() => {
    begun.current = null;
    empty.current = 0;
    setSpeaking(false);
    setPaused(false);
    setSentence(null);
    setWord(null);
  }, []);

  const speakUnit = useCallback(
    (index: number) => {
      const synth = synthesis();
      const state = live.current;
      const unit = state.units[index];
      const generation = ++run.current.generation;
      if (!synth || !unit) return;

      run.current.index = index;
      run.current.running = true;
      run.current.paused = false;
      begun.current = state.html;
      setSpeaking(true);
      setPaused(false);
      setSentence(unit);
      setWord(null);
      state.onOffset?.(unit.start);

      const utterance = new SpeechSynthesisUtterance(unit.text);
      held.current = utterance;
      if (state.voice) {
        utterance.voice = state.voice;
        utterance.lang = state.voice.lang;
      } else if (state.language) {
        utterance.lang = state.language;
      }
      utterance.rate = Math.min(4, Math.max(0.1, state.settings.speechRate / PLAIN_RATE));

      const after = () => {
        const next = index + 1;
        if (next < live.current.units.length) {
          speakUnit(next);
          return;
        }
        // The end of a chapter is not the end of the reading.
        const { chapter: at, chapters: total, onChapter: move } = live.current;
        if (at + 1 >= total || !move) {
          run.current.running = false;
          clear();
          return;
        }
        run.current.generation++;
        setSentence(null);
        setWord(null);
        move(at + 1);
      };

      utterance.onboundary = (event) => {
        if (generation !== run.current.generation) return;
        if (event.name && event.name !== "word") return;
        const at = unit.start + event.charIndex;
        const length =
          event.charLength > 0 ? event.charLength : wordLength(unit.text, event.charIndex);
        setWord({ start: at, end: Math.min(unit.end, at + length) });
      };
      utterance.onend = () => {
        if (generation === run.current.generation) after();
      };
      utterance.onerror = (event) => {
        if (generation !== run.current.generation) return;
        // Cancelling is how every other command reaches the synthesiser. It is
        // not a failure, and what follows the cancelled sentence is not wanted.
        if (event.error === "interrupted" || event.error === "canceled") return;
        after();
      };

      // An utterance queued in the same task as a cancel is dropped by WebKit.
      window.clearTimeout(timer.current);
      if (synth.speaking || synth.pending) {
        synth.cancel();
        timer.current = window.setTimeout(() => {
          if (generation === run.current.generation) synth.speak(utterance);
        }, 0);
      } else {
        synth.speak(utterance);
      }
    },
    [clear],
  );

  const stop = useCallback(() => {
    halt();
    clear();
  }, [halt, clear]);

  const start = useCallback(
    (offset = 0) => {
      const list = live.current.units;
      run.current.running = true;
      empty.current = 0;
      if (list.length === 0) {
        // Either the chapter has not arrived or it holds no prose. Both are
        // settled by the effect below, once there is text to settle them with.
        begun.current = null;
        setSpeaking(true);
        setPaused(false);
        return;
      }
      let index = list.findIndex((unit) => unit.end > offset);
      if (index < 0) index = list.length - 1;
      speakUnit(index);
    },
    [speakUnit],
  );

  const pause = useCallback(() => {
    const synth = synthesis();
    if (!synth || !run.current.running) return;
    synth.pause();
    run.current.paused = true;
    setPaused(true);
  }, []);

  const resume = useCallback(() => {
    const synth = synthesis();
    if (!synth || !run.current.running) return;
    synth.resume();
    run.current.paused = false;
    setPaused(false);
  }, []);

  const setRate = useCallback(
    (wpm: number) => {
      const next = Math.min(RATE.max, Math.max(RATE.min, Math.round(wpm)));
      if (next === live.current.settings.speechRate) return;
      onRate?.(next);
    },
    [onRate],
  );

  const faster = useCallback(
    () => setRate(settings.speechRate + RATE.step),
    [setRate, settings.speechRate],
  );
  const slower = useCallback(
    () => setRate(settings.speechRate - RATE.step),
    [setRate, settings.speechRate],
  );

  // Text for a chapter the voice has not begun. Either it asked for that
  // chapter, having run off the end of the one before, or the reader turned to
  // it while the voice was reading; both mean: pick up at the top of what has
  // arrived. `speaking` is a dependency because pressing start on a chapter
  // that holds no prose has to be settled here too.
  useEffect(() => {
    if (!run.current.running) return;
    if (begun.current === html || html.trim() === "") return;
    if (units.length > 0) {
      empty.current = 0;
      speakUnit(0);
      return;
    }
    const { chapter: at, chapters: total, onChapter: move } = live.current;
    if (empty.current >= EMPTY_LIMIT || at + 1 >= total || !move) {
      stop();
      return;
    }
    empty.current += 1;
    begun.current = html;
    move(at + 1);
  }, [html, units, speaking, speakUnit, stop]);

  // Pace and voice belong to an utterance already in flight and cannot be
  // changed under it, so the sentence begins again at the new pace. A pause is
  // left alone: the reader gets the new pace when they resume.
  const voiceKey = voice?.voiceURI ?? "";
  useEffect(() => {
    if (!run.current.running || run.current.paused) return;
    speakUnit(run.current.index);
  }, [settings.speechRate, voiceKey, speakUnit]);

  useEffect(() => halt, [halt]);

  return {
    available: synthesis() !== null,
    speaking,
    paused,
    sentence,
    word,
    voice,
    rate: settings.speechRate,
    start,
    pause,
    resume,
    stop,
    faster,
    slower,
  };
}

/* ---- Marking the sentence on the page ----------------------------------- */

/** Wash the range being spoken over the text, or clear it when there is none.
 *
 * The CSS Custom Highlight API paints without touching the DOM, which matters:
 * wrapping the sentence in an element would split text nodes under the
 * paginator's feet, move every offset it has measured, and reflow the column
 * three times a second. Where the engine has no highlight registry the text is
 * simply left unmarked; the voice still reads. */
export function markSpoken(root: HTMLElement | null, range: SpokenRange | null): void {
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

/** A DOM range over the same text offsets the reading surface addresses. The
 * node filter matches Paginator.buildMap: reference marks the interface added
 * are not part of the book's text. */
function spanOf(root: HTMLElement, range: SpokenRange): Range | null {
  const walker = document.createTreeWalker(root, NodeFilter.SHOW_TEXT, {
    acceptNode: (node) =>
      node.parentElement?.dataset.ref === undefined && node.nodeValue
        ? NodeFilter.FILTER_ACCEPT
        : NodeFilter.FILTER_REJECT,
  });
  const span = document.createRange();
  let at = 0;
  let opened = false;
  for (let node = walker.nextNode(); node; node = walker.nextNode()) {
    const text = node as Text;
    const end = at + text.data.length;
    if (!opened && range.start < end) {
      span.setStart(text, Math.max(0, range.start - at));
      opened = true;
    }
    if (opened && range.end <= end) {
      span.setEnd(text, Math.max(0, range.end - at));
      return span;
    }
    at = end;
  }
  return opened ? span : null;
}

/* ---- The chapter, as sentences ------------------------------------------ */

const TERMINATORS = new Set([".", "!", "?", "…", "‽", "。", "！", "？", "؟"]);
/** Full-width stops, which stand alone: CJK does not put spaces between
 * words, so nothing follows them to confirm the boundary. */
const WIDE = new Set(["。", "！", "？"]);
/** Marks that belong to the sentence that ends before them. */
const CLOSERS = new Set(['"', "'", "»", "”", "’", "›", ")", "]", "」", "』"]);
/** Where a sentence too long to speak in one breath may be cut. */
const LESSER = new Set([";", ":", ",", "—", "–"]);

/** Elements that begin a new run of speech whatever the punctuation says. */
const BLOCKS = new Set([
  "ADDRESS", "ARTICLE", "ASIDE", "BLOCKQUOTE", "BR", "CAPTION", "DD", "DIV", "DL", "DT",
  "FIGCAPTION", "FIGURE", "FOOTER", "H1", "H2", "H3", "H4", "H5", "H6", "HEADER", "HR",
  "LI", "MAIN", "NAV", "OL", "P", "PRE", "SECTION", "TABLE", "TD", "TH", "TR", "UL",
]);

/** Words that end in a full stop without ending a sentence. */
const ABBREVIATIONS = new Set([
  "mr", "mrs", "ms", "dr", "prof", "st", "sr", "jr", "rev", "hon", "capt", "gen", "col",
  "lt", "sgt", "vs", "etc", "cf", "ca", "approx", "no", "vol", "ch", "chap", "pp", "fig",
  "ed", "eds", "trans", "ibid", "op", "cit", "al", "inc", "ltd", "co", "jan", "feb", "mar",
  "apr", "jun", "jul", "aug", "sept", "sep", "oct", "nov", "dec",
  // Russian abbreviations end in a stop as often as English ones do.
  "т", "г", "гг", "стр", "рис", "изд", "им", "св", "тыс", "млн", "руб",
]);

const LETTER = /[\p{L}\p{N}]/u;
const SPACE = /\s/;

/** The chapter's visible text, and where its blocks begin. */
function readChapter(html: string): { text: string; breaks: number[] } {
  if (!html || typeof document === "undefined") return { text: "", breaks: [] };
  // An inert document: nothing here loads an image or runs a script, and the
  // parse is the same one `innerHTML` performs on the reading surface, so the
  // offsets are the same offsets.
  const inert = document.implementation.createHTMLDocument("");
  inert.body.innerHTML = html;
  const walker = inert.createTreeWalker(inert.body, NodeFilter.SHOW_ELEMENT | NodeFilter.SHOW_TEXT);
  const parts: string[] = [];
  const breaks: number[] = [];
  let total = 0;
  for (let node = walker.nextNode(); node; node = walker.nextNode()) {
    if (node.nodeType === Node.ELEMENT_NODE) {
      if (BLOCKS.has((node as Element).tagName)) breaks.push(total);
      continue;
    }
    const data = (node as Text).data;
    parts.push(data);
    total += data.length;
  }
  return { text: parts.join(""), breaks };
}

/** The chapter split into utterances, in reading order. */
export function sentencesOf(html: string): Sentence[] {
  const { text, breaks } = readChapter(html);
  if (text.length === 0) return [];
  const edges = [...new Set([0, ...breaks, text.length])].sort((a, b) => a - b);
  const out: Sentence[] = [];
  for (let i = 0; i < edges.length - 1; i++) {
    const from = edges[i];
    const to = edges[i + 1];
    if (from === undefined || to === undefined) continue;
    splitBlock(text, from, to, out);
  }
  return out;
}

function splitBlock(text: string, from: number, to: number, out: Sentence[]): void {
  let start = skipSpace(text, from, to);
  let at = start;
  while (at < to) {
    const char = text[at] ?? "";
    if (TERMINATORS.has(char) && ends(text, at, to)) {
      let after = at + 1;
      while (after < to && (TERMINATORS.has(text[after] ?? "") || CLOSERS.has(text[after] ?? ""))) {
        after++;
      }
      emit(text, start, after, out);
      start = skipSpace(text, after, to);
      at = start;
      continue;
    }
    if (at - start >= LONGEST) {
      const cut = lateCut(text, start, at);
      emit(text, start, cut, out);
      start = skipSpace(text, cut, to);
      at = start;
      continue;
    }
    at++;
  }
  emit(text, start, to, out);
}

/** Whether the mark at `at` is the end of a sentence rather than an initial, an
 * abbreviation, a decimal point or the close of a line of dialogue. */
function ends(text: string, at: number, to: number): boolean {
  const mark = text[at] ?? "";
  // A full-width stop is a boundary on its own: these scripts do not space
  // their words, so there is nothing to look for after it.
  const wide = WIDE.has(mark);
  let after = at + 1;
  while (after < to && (TERMINATORS.has(text[after] ?? "") || CLOSERS.has(text[after] ?? ""))) {
    after++;
  }
  if (wide) return true;
  if (after < to && !SPACE.test(text[after] ?? "")) return false;

  if (mark === ".") {
    let head = at;
    while (head > 0 && LETTER.test(text[head - 1] ?? "")) head--;
    const word = text.slice(head, at);
    // "J. R. R." and "Mr. Bennet" carry on; so does "1.5".
    if (word.length <= 1) return false;
    if (ABBREVIATIONS.has(word.toLowerCase())) return false;
  }

  for (let i = after; i < to; i++) {
    const char = text[i] ?? "";
    if (SPACE.test(char)) continue;
    if (!LETTER.test(char)) return true;
    // A lower-case word after the stop is a continuation: the attribution that
    // follows a line of dialogue, or a stop that was never the end of
    // anything. In a script without case the two forms are equal, and it has
    // ended.
    return !(char === char.toLowerCase() && char !== char.toUpperCase());
  }
  return true;
}

/** Where to cut a sentence that has run past a breath: the last lesser mark,
 * else the last space, else here. */
function lateCut(text: string, start: number, limit: number): number {
  const floor = start + Math.floor(LONGEST / 3);
  for (let i = limit; i > floor; i--) {
    if (LESSER.has(text[i - 1] ?? "")) return i;
  }
  for (let i = limit; i > floor; i--) {
    if (SPACE.test(text[i - 1] ?? "")) return i;
  }
  return limit;
}

function emit(text: string, from: number, to: number, out: Sentence[]): void {
  let end = to;
  while (end > from && SPACE.test(text[end - 1] ?? "")) end--;
  const start = skipSpace(text, from, end);
  if (end <= start) return;
  const body = text.slice(start, end);
  // A run with no letter or figure in it — a row of asterisks, a lone dash —
  // is furniture, not speech.
  if (!LETTER.test(body)) return;
  out.push({ start, end, text: body });
}

function skipSpace(text: string, from: number, to: number): number {
  let at = from;
  while (at < to && SPACE.test(text[at] ?? "")) at++;
  return at;
}

function wordLength(text: string, at: number): number {
  let end = at;
  while (end < text.length && !SPACE.test(text[end] ?? " ")) end++;
  return Math.max(1, end - at);
}
