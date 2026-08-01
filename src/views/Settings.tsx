/* The settings, set as a specimen sheet.
 *
 * Type founders sold their faces by printing a sheet: a block of the face, its
 * name beneath, and a paragraph of real prose so a printer could see what he
 * was buying before he bought it. That is what this screen is. The paper stocks
 * and the reading faces are specimens; everything else is a line of type with
 * its value at the right, adjusted by clicking it, dragging across it, or the
 * arrow keys. The proof at the head of the sheet is set with whatever is
 * currently chosen, so the reader sees the result before committing to it.
 *
 * Every value goes through the shell, which persists it. */

import {
  useCallback,
  useEffect,
  useMemo,
  useRef,
  useState,
  type CSSProperties,
  type ReactNode,
} from "react";
import { useShell } from "../App";
import { Control } from "../components/Control";
import {
  FACES,
  STOCKS,
  type Face,
  type Flow,
  type NotesPlacement,
  type ResolvedStock,
  type Stock,
} from "../types";
import "../styles/settings.css";

/* Melville, Moby-Dick, 1851. Out of copyright, and two paragraphs of it are
 * enough to show a measure, a leading and a paragraph space at once. */
const PROOF_OPENING =
  "Call me Ishmael. Some years ago — never mind how long precisely — having little " +
  "or no money in my purse, and nothing particular to interest me on shore, I thought " +
  "I would sail about a little and ";
const PROOF_MARKED = "see the watery part of the world";
const PROOF_SECOND =
  "It is a way I have of driving off the spleen and regulating the circulation. Whenever I find myself growing grim about the mouth, I account it high time to get to sea as soon as I can.";

/** The three lines of a specimen block, kept short enough to sit on one line. */
const SPECIMEN_LINES = ["Some years ago, having", "little or no money in", "my purse, and nothing"];
/** Which of those lines carries the reader's mark. */
const SPECIMEN_MARKED = 1;

/* A face is shown on one line at the size prose is set in, and the line runs
 * past the edge of the block and is cut there, as a specimen line is cut at
 * the trim. Long enough that no window leaves white space at its end. */
const FACE_LINE_OPENING = "Some years ago, having little or no money in my purse, and ";
const FACE_LINE_MARKED = "nothing particular";
const FACE_LINE_CLOSING = " to interest me on shore, I thought I would sail about a little";

/* An utterance's `rate` is a multiple of the voice's own pace, and every macOS
 * voice speaks at about this many words a minute at 1. */
const PLAIN_RATE = 200;

const SIZE = { min: 15, max: 28, step: 1 };
const MEASURE = { min: 48, max: 86, step: 1 };
const LEADING = { min: 1.35, max: 2.0, step: 0.05 };
const SPEECH_RATE = { min: 120, max: 320, step: 10 };

const PARAGRAPH_SPACES: readonly { value: number; label: string }[] = [
  { value: 0, label: "none, indented instead" },
  { value: 0.5, label: "half a line" },
  { value: 1, label: "a full line" },
];

const FLOWS: readonly { value: Flow; label: string }[] = [
  { value: "page", label: "in pages, turned" },
  { value: "scroll", label: "one running column" },
];

const NOTES: readonly { value: NotesPlacement; label: string }[] = [
  { value: "margin", label: "in the outer margin" },
  { value: "inline", label: "in the text itself" },
];

interface Palette {
  paper: string;
  ink: string;
  muted: string;
  rule: string;
  rubric: string;
}

const PALETTE_PROPERTIES: readonly (readonly [keyof Palette, string])[] = [
  ["paper", "--paper"],
  ["ink", "--ink"],
  ["muted", "--ink-muted"],
  ["rule", "--rule"],
  ["rubric", "--rubric"],
];

interface Tokens {
  stocks: Partial<Record<ResolvedStock, Palette>>;
  faces: Partial<Record<Face, string>>;
}

const RESOLVED: readonly ResolvedStock[] = STOCKS.filter(
  (stock): stock is { key: ResolvedStock; name: string; note: string } => stock.key !== "auto",
).map((stock) => stock.key);

const normalise = (selector: string) => selector.replace(/["'\s]/g, "");

/** Every style rule the document has loaded, imports included. */
function everyRule(): CSSStyleRule[] {
  const found: CSSStyleRule[] = [];
  const walk = (sheet: CSSStyleSheet) => {
    let rules: CSSRuleList;
    try {
      rules = sheet.cssRules;
    } catch {
      return; // A sheet from another origin. Nothing here to read.
    }
    for (const rule of Array.from(rules)) {
      if (rule instanceof CSSImportRule) {
        if (rule.styleSheet) walk(rule.styleSheet);
      } else if (rule instanceof CSSStyleRule) {
        found.push(rule);
      }
    }
  };
  for (const sheet of Array.from(document.styleSheets)) walk(sheet);
  return found;
}

/* The specimens have to be drawn in the stock they name, and all nine are on
 * screen at once — so nine palettes are needed while only one of them is the
 * document's. Rather than write those colours out a second time (they are
 * prescribed in tokens.css, and a copy would drift), read them back out of the
 * stylesheet the browser has already parsed. Same for the two reading faces
 * that are not the default. */
function readTokens(): Tokens {
  const stocks: Partial<Record<ResolvedStock, Palette>> = {};
  const faces: Partial<Record<Face, string>> = {};
  const rules = everyRule();
  const declaring = (selector: string) => {
    const wanted = normalise(selector);
    return rules.filter((rule) =>
      rule.selectorText.split(",").some((one) => normalise(one) === wanted),
    );
  };

  const base: Partial<Palette> = {};
  for (const rule of declaring(":root")) {
    for (const [key, property] of PALETTE_PROPERTIES) {
      const value = rule.style.getPropertyValue(property).trim();
      if (value) base[key] = value;
    }
  }

  for (const stock of RESOLVED) {
    const merged: Partial<Palette> = { ...base };
    for (const rule of declaring(`:root[data-stock="${stock}"]`)) {
      for (const [key, property] of PALETTE_PROPERTIES) {
        const value = rule.style.getPropertyValue(property).trim();
        if (value) merged[key] = value;
      }
    }
    if (merged.paper && merged.ink && merged.muted && merged.rule && merged.rubric) {
      stocks[stock] = merged as Palette;
    }
  }

  for (const face of FACES) {
    if (face.key === "literata") {
      faces[face.key] = "var(--family)";
      continue;
    }
    for (const rule of declaring(`:root[data-face="${face.key}"]`)) {
      const value = rule.style.getPropertyValue("--family-reading").trim();
      if (value) faces[face.key] = value;
    }
  }

  return { stocks, faces };
}

interface SpecimenItem<T extends string> {
  key: T;
  name: string;
  note: string;
}

interface SpecimenGroupProps<T extends string> {
  label: string;
  className: string;
  items: readonly SpecimenItem<T>[];
  value: T;
  onPick: (key: T) => void;
  /** The block above the name: what the specimen is a specimen of. */
  render: (item: SpecimenItem<T>, selected: boolean) => ReactNode;
  styleFor?: (item: SpecimenItem<T>) => CSSProperties | undefined;
}

/** A row of specimens, chosen the way a set of radio buttons is chosen: one
 * stop for the whole group, arrows to move within it. */
function SpecimenGroup<T extends string>({
  label,
  className,
  items,
  value,
  onPick,
  render,
  styleFor,
}: SpecimenGroupProps<T>) {
  const group = useRef<HTMLDivElement | null>(null);
  const at = Math.max(
    0,
    items.findIndex((item) => item.key === value),
  );

  const move = (to: number) => {
    const index = (to + items.length) % items.length;
    const next = items[index];
    if (!next) return;
    onPick(next.key);
    group.current?.querySelectorAll<HTMLElement>('[role="radio"]')[index]?.focus();
  };

  return (
    <div
      className={className}
      role="radiogroup"
      aria-label={label}
      ref={group}
      onKeyDown={(event) => {
        switch (event.key) {
          case "ArrowRight":
          case "ArrowDown":
            move(at + 1);
            break;
          case "ArrowLeft":
          case "ArrowUp":
            move(at - 1);
            break;
          case "Home":
            move(0);
            break;
          case "End":
            move(items.length - 1);
            break;
          default:
            return;
        }
        event.preventDefault();
      }}
    >
      {items.map((item, index) => {
        const selected = index === at;
        return (
          <button
            key={item.key}
            type="button"
            role="radio"
            aria-checked={selected}
            aria-label={`${item.name}, ${item.note}`}
            className="specimen"
            tabIndex={selected ? 0 : -1}
            style={styleFor?.(item)}
            onClick={() => onPick(item.key)}
          >
            {render(item, selected)}
            <span className="specimen__name">{item.name}</span>
            <span className="specimen__note">{item.note}</span>
          </button>
        );
      })}
    </div>
  );
}

/** The voices the system has, once it has got round to listing them. */
function useVoices(languages: readonly string[]): SpeechSynthesisVoice[] {
  const [all, setAll] = useState<SpeechSynthesisVoice[]>([]);
  const wanted = languages.join(" ");

  useEffect(() => {
    if (typeof window === "undefined" || !("speechSynthesis" in window)) return;
    const synth = window.speechSynthesis;
    const read = () => setAll(synth.getVoices());
    read();
    // Chromium and WKWebView both hand the list over asynchronously.
    synth.addEventListener("voiceschanged", read);
    return () => synth.removeEventListener("voiceschanged", read);
  }, []);

  return useMemo(() => {
    const tags = wanted.split(" ").filter(Boolean);
    const mine = all.filter((voice) =>
      tags.some((tag) => voice.lang.toLowerCase().replace("_", "-").startsWith(tag)),
    );
    // A reader whose languages the system cannot speak is better off with the
    // whole list than with an empty one.
    return mine.length > 0 ? mine : all;
  }, [all, wanted]);
}

export interface SettingsProps {
  /** The book being read, so the way out leads back to it. */
  bookId?: string | null;
  /** The language of that book, which decides the voices worth offering. */
  language?: string | null;
  /** Overrides the default way out, for a host that shows this as a page. */
  onClose?: () => void;
}

export function Settings({ bookId = null, language = null, onClose }: SettingsProps) {
  const { go, settings, update } = useShell();
  const [tokens, setTokens] = useState<Tokens>(readTokens);
  const [system, setSystem] = useState<ResolvedStock>(() =>
    typeof window !== "undefined" && window.matchMedia("(prefers-color-scheme: dark)").matches
      ? "night"
      : "paper",
  );
  const [speaking, setSpeaking] = useState(false);

  // The stylesheet may not have been parsed when this first rendered. One
  // second look after mounting; never a third, or an unreadable sheet would
  // spin here forever.
  useEffect(() => {
    setTokens((current) =>
      Object.keys(current.stocks).length < RESOLVED.length ? readTokens() : current,
    );
  }, []);

  useEffect(() => {
    const dark = window.matchMedia("(prefers-color-scheme: dark)");
    const apply = () => setSystem(dark.matches ? "night" : "paper");
    apply();
    dark.addEventListener("change", apply);
    return () => dark.removeEventListener("change", apply);
  }, []);

  const leave = useCallback(() => {
    if (onClose) {
      onClose();
      return;
    }
    go(bookId ? { kind: "reader", bookId } : { kind: "index" });
  }, [go, bookId, onClose]);

  useEffect(() => {
    const onKey = (event: KeyboardEvent) => {
      if (event.key !== "Escape") return;
      leave();
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [leave]);

  useEffect(() => {
    return () => {
      if (typeof window !== "undefined" && "speechSynthesis" in window) {
        window.speechSynthesis.cancel();
      }
    };
  }, []);

  const languages = useMemo(() => {
    const tags = [typeof navigator === "undefined" ? "" : navigator.language, language ?? ""];
    return tags
      .map((tag) => tag.toLowerCase().split("-")[0] ?? "")
      .filter((tag, index, list) => tag.length > 0 && list.indexOf(tag) === index);
  }, [language]);
  const voices = useVoices(languages);

  const voiceOptions = useMemo(() => {
    const options = [
      { value: null as string | null, label: "the system voice" },
      ...voices.map((voice) => ({ value: voice.voiceURI as string | null, label: voice.name })),
    ];
    // A voice chosen for another language, or on another machine, still has to
    // show as the one in use rather than silently reading as the default.
    const chosen = settings.speechVoice;
    if (chosen && !options.some((option) => option.value === chosen)) {
      options.push({ value: chosen, label: chosen });
    }
    return options;
  }, [voices, settings.speechVoice]);

  const stockItems = useMemo<SpecimenItem<Stock>[]>(
    () =>
      STOCKS.map((stock) =>
        stock.key === "auto"
          ? {
              ...stock,
              note: `follows the system, which is ${
                STOCKS.find((one) => one.key === system)?.name.toLowerCase() ?? system
              } just now`,
            }
          : { ...stock },
      ),
    [system],
  );

  const readAloud = () => {
    if (typeof window === "undefined" || !("speechSynthesis" in window)) return;
    const synth = window.speechSynthesis;
    synth.cancel();
    if (speaking) {
      setSpeaking(false);
      return;
    }
    const utterance = new SpeechSynthesisUtterance(
      `${PROOF_OPENING}${PROOF_MARKED}. ${PROOF_SECOND}`,
    );
    utterance.rate = settings.speechRate / PLAIN_RATE;
    const chosen = voices.find((voice) => voice.voiceURI === settings.speechVoice);
    if (chosen) {
      utterance.voice = chosen;
      utterance.lang = chosen.lang;
    }
    utterance.onend = () => setSpeaking(false);
    utterance.onerror = () => setSpeaking(false);
    synth.speak(utterance);
    setSpeaking(true);
  };

  const proofStyle = {
    lineHeight: settings.leading,
    textAlign: settings.justified ? "justify" : "start",
    hyphens: settings.hyphenate ? "auto" : "manual",
    WebkitHyphens: settings.hyphenate ? "auto" : "manual",
    "--paragraph-space": `calc(var(--baseline) * ${settings.paragraphSpace})`,
    // With no space between them, paragraphs are told apart the way a book
    // tells them apart: by indenting the second and every one after it.
    "--paragraph-indent":
      settings.paragraphSpace === 0 ? "calc(var(--baseline) * 2)" : "0",
  } as CSSProperties;

  /** The three lines of a specimen: the stock's ink, its mark, its muted ink. */
  const lines = (mark: (line: string) => ReactNode, muted?: CSSProperties) =>
    SPECIMEN_LINES.map((line, index) => (
      <span
        className="specimen__line"
        key={line}
        style={index === SPECIMEN_LINES.length - 1 ? muted : undefined}
      >
        {index === SPECIMEN_MARKED ? mark(line) : line}
      </span>
    ));

  return (
    <main className="settings">
      <div className="settings__sheet">
        <div className="settings__head">
          <h1 className="furniture settings__title">settings</h1>
          <button type="button" className="furniture settings__exit" onClick={leave}>
            {bookId ? "back to the book" : "back to the library"}
          </button>
        </div>
        <div className="settings__proof" lang="en" style={proofStyle}>
          <p className="settings__paragraph">
            {PROOF_OPENING}
            <span className="settings__mark">{PROOF_MARKED}</span>.
          </p>
          <p className="settings__paragraph">{PROOF_SECOND}</p>
        </div>
      </div>

      <section className="settings__group" aria-label="Paper">
        <h2 className="furniture settings__group-head">paper</h2>
        <SpecimenGroup<Stock>
          label="Paper stock"
          className="specimens"
          items={stockItems}
          value={settings.stock}
          onPick={(stock) => update({ stock })}
          render={(item, selected) => {
            const palette =
              tokens.stocks[item.key === "auto" ? system : (item.key as ResolvedStock)];
            return (
              <span
                className="specimen__block"
                style={
                  palette
                    ? {
                        background: palette.paper,
                        color: palette.ink,
                        borderColor: selected ? palette.ink : palette.rule,
                      }
                    : undefined
                }
              >
                {lines(
                  (line) => (
                    <span
                      className="settings__mark"
                      style={
                        palette
                          ? {
                              background: `color-mix(in oklab, ${palette.rubric} 18%, transparent)`,
                            }
                          : undefined
                      }
                    >
                      {line}
                    </span>
                  ),
                  palette ? { color: palette.muted } : undefined,
                )}
              </span>
            );
          }}
        />
      </section>

      <section className="settings__group" aria-label="Type">
        <h2 className="furniture settings__group-head">type</h2>
        <SpecimenGroup<Face>
          label="Reading face"
          className="specimens specimens--faces"
          items={FACES}
          value={settings.face}
          onPick={(face) => update({ face })}
          styleFor={(item) => ({ fontFamily: tokens.faces[item.key] })}
          render={() => (
            <span className="specimen__block specimen__block--face">
              <span className="specimen__line">
                {FACE_LINE_OPENING}
                <span className="settings__mark">{FACE_LINE_MARKED}</span>
                {FACE_LINE_CLOSING}
              </span>
            </span>
          )}
        />
        <div className="controls">
          <Control
            kind="number"
            label="Size"
            value={settings.size}
            min={SIZE.min}
            max={SIZE.max}
            step={SIZE.step}
            format={(value) => `${value} point`}
            onChange={(size) => update({ size })}
          />
          <Control
            kind="number"
            label="Measure"
            note="how wide the column of text runs"
            value={settings.measure}
            min={MEASURE.min}
            max={MEASURE.max}
            step={MEASURE.step}
            format={(value) => `${value} characters`}
            onChange={(measure) => update({ measure })}
          />
          <Control
            kind="number"
            label="Leading"
            note="the distance between lines, as a multiple of the size"
            value={settings.leading}
            min={LEADING.min}
            max={LEADING.max}
            step={LEADING.step}
            format={(value) => value.toFixed(2)}
            onChange={(leading) => update({ leading })}
          />
          <Control<number>
            kind="choice"
            label="Space between paragraphs"
            value={settings.paragraphSpace}
            options={PARAGRAPH_SPACES}
            onChange={(paragraphSpace) => update({ paragraphSpace })}
          />
        </div>
      </section>

      <section className="settings__group" aria-label="Setting">
        <h2 className="furniture settings__group-head">setting</h2>
        <div className="controls">
          <Control
            kind="switch"
            label="Justified"
            note="the value at the right is set as the text will be"
            value={settings.justified}
            labels={["ragged right", "flush left and right"]}
            display={[
              <span className="settings__ragged">ragged right</span>,
              <span className="settings__justified">flush left and right</span>,
            ]}
            onChange={(justified) => update({ justified })}
          />
          <Control
            kind="switch"
            label="Hyphenated"
            note="in the language of the book, not always English"
            value={settings.hyphenate}
            labels={["whole words only", "broken with a hyphen"]}
            display={[
              <span className="settings__unbroken" lang="en">
                hyphenation
              </span>,
              /* The soft hyphen is a break the word carries with it, so the
               * example shows a hyphen even on an engine that ships no
               * hyphenation dictionary. Where there is one — WKWebView has
               * one — it is free to break the word at its own point instead. */
              <span className="settings__broken" lang="en">
                {"hyphen\u00ADation"}
              </span>,
            ]}
            onChange={(hyphenate) => update({ hyphenate })}
          />
        </div>
      </section>

      <section className="settings__group" aria-label="Reading">
        <h2 className="furniture settings__group-head">reading</h2>
        <div className="controls">
          <Control<Flow>
            kind="choice"
            label="Flow"
            value={settings.flow}
            options={FLOWS}
            onChange={(flow) => update({ flow })}
          />
          <Control<NotesPlacement>
            kind="choice"
            label="Notes"
            value={settings.notes}
            options={NOTES}
            onChange={(notes) => update({ notes })}
          />
          <Control
            kind="switch"
            label="Click to turn the page"
            note="the outer third of the page on each side"
            value={settings.clickToTurn}
            labels={["off", "on"]}
            onChange={(clickToTurn) => update({ clickToTurn })}
          />
          <Control
            kind="switch"
            label="Hide the running head and folio"
            value={settings.hideChrome}
            labels={["never", "while reading"]}
            onChange={(hideChrome) => update({ hideChrome })}
          />
        </div>
      </section>

      <section className="settings__group" aria-label="Speech">
        <h2 className="furniture settings__group-head">speech</h2>
        <div className="controls">
          <Control
            kind="number"
            label="Rate"
            value={settings.speechRate}
            min={SPEECH_RATE.min}
            max={SPEECH_RATE.max}
            step={SPEECH_RATE.step}
            format={(value) => `${value} words a minute`}
            onChange={(speechRate) => update({ speechRate })}
          />
          <Control<string | null>
            kind="choice"
            label="Voice"
            note={
              voices.length > 0
                ? "the voices this Mac has for these languages"
                : "this Mac lists no voices"
            }
            value={settings.speechVoice}
            options={voiceOptions}
            onChange={(speechVoice) => update({ speechVoice })}
          />
          <button type="button" className="control control--action" onClick={readAloud}>
            <span className="control__label">Hear the paragraph above</span>
            <span className="control__value">{speaking ? "stop" : "read it aloud"}</span>
          </button>
        </div>
      </section>

      <p className="settings__foot">
        Every setting here holds for every book in the library, and is kept with it.
      </p>
    </main>
  );
}
