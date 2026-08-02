/* The settings, as a sheet laid on the page.
 *
 * A type founder sold his faces by printing a specimen sheet: a block of the
 * face, its name beneath, and a paragraph of real prose so a printer could see
 * what he was buying before he bought it. That is still what this is — but it
 * is no longer a place you go to. It is a sheet laid over the page you are
 * reading, covering part of the window and leaving the rest of the book in
 * view, because what is being set is the setting of that page. Change the size
 * and the book behind changes with it.
 *
 * The five groups are chips across the head. The proof under them is the
 * reader's own current page where there is one and the fixture prose where
 * there is not. Everything below is a line of type — the name of a setting at
 * the left, and at the right the control that sets it.
 *
 * That last part is what changed. For three versions the value at the right was
 * a word: "two pages", "19 point", "in the outer margin", in ink against muted
 * ink, and the reader was expected to work out that the word could be pressed,
 * dragged and stepped through. It could not be worked out. DESIGN §6b is the
 * answer, and every value on this sheet is now a Stepper, a Toggle or a Choice
 * from components/ui.tsx — a boundary, four states, and nothing under two and a
 * half baselines. Only the specimens keep a shape of their own, because a paper
 * stock cannot be named in a chip.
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
import { useLang, useLangSetting, type Words } from "../hooks/useLang";
import { SpecimenGroup, type SpecimenItem } from "../components/Control";
import { Button, Choice, Group, Row, Stepper, Toggle } from "../components/ui";
import { api } from "../lib/ipc";
import {
  FACES,
  INKS,
  LANGS,
  STOCKS,
  type Face,
  type Flow,
  type FootnoteSpeech,
  type Lang,
  type MarkerInk,
  type NotesPlacement,
  type ResolvedStock,
  type Stock,
  type Voice,
} from "../types";
import "../styles/settings.css";

/* The proof, the specimen block and the specimen line are prose, and prose is
 * in the catalogue: `settings.proof.*`, `settings.specimen.*`,
 * `settings.faceLine.*`. A specimen sheet is set in a language to show what
 * that language looks like at a measure and a leading, so a translation should
 * carry prose of its own rather than this transliterated.
 *
 * The English is Melville, Moby-Dick, 1851, out of copyright. It is the proof
 * only when no book is open; a reader with a book in hand is shown their own
 * page instead. */

/** Which of a specimen block's three lines carries the reader's mark. */
const SPECIMEN_MARKED = 1;

/* An utterance's `rate` is a multiple of the voice's own pace, and every macOS
 * voice speaks at about this many words a minute at 1. */
const PLAIN_RATE = 200;

/** Characters of the reader's own page taken as the proof. About a page of
 * prose at any size the reader can ask for; the sheet clips what it cannot
 * show. */
const PROOF_CHARS = 900;

/* When a set of chips stands at the right of a row and when it takes the width
 * of the sheet under its own name. A value at the right of a line is short by
 * definition — "Pages", "Ochre" — and four of those sit comfortably against the
 * trailing edge. Three sentences, or thirty-six languages, do not: they wrap
 * into a column of chips down the right-hand side with the name of the setting
 * stranded beside them, which is no longer a row. Counted in characters rather
 * than measured, because a layout that has to be measured before it can be
 * drawn is a layout that flickers. */
const CHIPS_IN_A_ROW = 4;
const CHARACTERS_IN_A_ROW = 30;

const SIZE = { min: 15, max: 28, step: 1 };
const MEASURE = { min: 48, max: 86, step: 1 };
const LEADING = { min: 1.35, max: 2.0, step: 0.05 };
const SPEECH_RATE = { min: 120, max: 320, step: 10 };

/* The three silences, in milliseconds, held to the ranges the engine holds them
 * to — src-tauri/src/commands.rs clamps a stored document to exactly these, so
 * a value this sheet offers is a value that survives being written down.
 *
 * They are the difference between a robot and a reader. A synthesiser given two
 * sentences with nothing between them runs them together, and no voice, however
 * good, recovers from that. */
const PAUSE_SENTENCE = { min: 0, max: 3_000, step: 50 };
const PAUSE_PARAGRAPH = { min: 0, max: 5_000, step: 50 };
const PAUSE_SECTION = { min: 0, max: 10_000, step: 100 };

interface Option<T> {
  value: T;
  label: string;
}

/* Each of these is a value and the key that names it; the words are looked up
 * where the set is built, so a change of language re-writes every chip. */
const FOOTNOTES: readonly [FootnoteSpeech, string][] = [
  ["skip", "settings.footnotes.skip"],
  ["after", "settings.footnotes.after"],
  ["inline", "settings.footnotes.inline"],
];

const PARAGRAPH_SPACES: readonly [number, string][] = [
  [0, "settings.paragraphSpace.indented"],
  [0.5, "settings.paragraphSpace.half"],
  [1, "settings.paragraphSpace.full"],
];

const FLOWS: readonly [Flow, string][] = [
  ["page", "settings.flow.page"],
  ["scroll", "settings.flow.scroll"],
];

const NOTES: readonly [NotesPlacement, string][] = [
  ["margin", "settings.notes.margin"],
  ["inline", "settings.notes.inline"],
];

/** A set of chips, in the language the interface is speaking. */
const chipsOf = <T,>(w: Words, pairs: readonly [T, string][]): Option<T>[] =>
  pairs.map(([value, key]) => ({ value, label: w.t(key) }));

/* The languages DeepL will translate into. They are written as BCP-47 tags,
 * which is what Settings.translateTo holds; the service's own codes (EN-GB,
 * PT-BR, ZH-HANT) are the same tags in another case, and the shell puts them
 * in the case the service wants.
 *
 * The names are not written out here. Intl.DisplayNames has all of them, in
 * the reader's own language rather than in English, and a hand-kept list of
 * thirty-six names is thirty-six chances to be wrong about somebody's. */
const TRANSLATE_INTO: readonly string[] = [
  "ar", "bg", "cs", "da", "de", "el", "en-GB", "en-US", "es", "et", "fi", "fr",
  "he", "hu", "id", "it", "ja", "ko", "lt", "lv", "nb", "nl", "pl", "pt-BR",
  "pt-PT", "ro", "ru", "sk", "sl", "sv", "th", "tr", "uk", "vi", "zh-Hans",
  "zh-Hant",
];

type Tab = "paper" | "type" | "setting" | "reading" | "speech";

/* The chip at the head of each group, and the name of the panel it opens. The
 * first chip says the same word as the stock called Paper and takes its key;
 * the panel it opens is the paper stock, which is a longer thing to say. */
const TABS: readonly [Tab, string][] = [
  ["paper", "stock.paper"],
  ["type", "settings.tab.type"],
  ["setting", "settings.tab.setting"],
  ["reading", "settings.tab.reading"],
  ["speech", "settings.tab.speech"],
];

const TAB_NAMES: Record<Tab, string> = {
  paper: "settings.paperStock",
  type: "settings.tab.type",
  setting: "settings.howSet",
  reading: "settings.tab.reading",
  speech: "settings.tab.speech",
};

/* Which tab was last open. A sheet put down and picked up again is the same
 * sheet: it is not turned back to its first page in between. It is deliberately
 * not a stored setting — where the reader was a minute ago is not something
 * that should still be true tomorrow morning. */
let openTab: Tab = "paper";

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

/* ---- The two shapes a setting takes -------------------------------------- */

/** A line of the sheet: the name at the left, the control that sets it at the
 * right. Row draws no boundary of its own and nothing in it is pressable but
 * the control — which is exactly right here, because the row is a label and the
 * control is the thing. */
function Setting({
  label,
  note,
  children,
}: {
  label: string;
  note?: string;
  children: ReactNode;
}) {
  return <Row title={label} note={note} trailing={children} />;
}

interface PickProps<T> {
  label: string;
  note?: string;
  value: T;
  options: readonly Option<T>[];
  onChange: (value: T) => void;
}

/** A choice among named options. A few short ones stand as chips at the right
 * of their row like any other value; a long set takes the width of the sheet
 * under its own name, because thirty-six languages ragged against a trailing
 * edge is not a value, it is a paragraph. */
function Pick<T extends string | number | null>({
  label,
  note,
  value,
  options,
  onChange,
}: PickProps<T>) {
  const chips = (
    <Choice<T> label={label} value={value} options={options} onChange={onChange} />
  );
  const short =
    options.length <= CHIPS_IN_A_ROW &&
    options.reduce((sum, option) => sum + option.label.length, 0) <= CHARACTERS_IN_A_ROW;
  if (short) {
    return <Setting label={label} note={note}>{chips}</Setting>;
  }
  return (
    <div className="settings__wide">
      <span className="furniture settings__name">{label}</span>
      {note && <p className="settings__note">{note}</p>}
      {chips}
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

/** Every voice the engine can render a whole book with: the ones on this Mac,
 * the ones it would fetch first, and the ones a service key has been kept for.
 *
 * Asked once, when the sheet is opened. The sheet only chooses among what is
 * already there — fetching a voice, or keeping a key for one, is the studio's
 * business, because both take a decision the reader has to be shown the size
 * and the cost of. */
function useNarrationVoices(): Voice[] {
  const [voices, setVoices] = useState<Voice[]>([]);

  useEffect(() => {
    let live = true;
    void api()
      .then((engine) => engine.voices())
      .then((found) => {
        if (live) setVoices(found);
      })
      .catch(() => undefined);
    return () => {
      live = false;
    };
  }, []);

  return voices;
}

/** A silence, as the stepper's figure shows it. Milliseconds throughout rather
 * than seconds past a thousand: one unit does not shimmer as the value crosses
 * it. */
function silence(w: Words, value: number): string {
  const whole = Math.max(0, Math.round(value));
  return whole === 0 ? w.t("settings.silence.none") : w.number(whole);
}

/** The same silence, said rather than set. */
function spokenSilence(w: Words, value: number): string {
  const whole = Math.max(0, Math.round(value));
  return whole === 0 ? w.t("settings.silence.noPause") : w.t("unit.milliseconds", { count: whole });
}

/** A voice by name, and what it wants before it can speak. A voice that has to
 * be fetched still stands in the list: it is a voice this machine can have,
 * and hiding it is how a reader concludes there are none. */
function voiceName(w: Words, voice: Voice): string {
  if (voice.download && !voice.download.installed) {
    return w.t("settings.voice.toFetch", { voice: voice.name });
  }
  return voice.name;
}

interface Proof {
  /** The paragraphs to set, in the order they are on the page. */
  paragraphs: string[];
  /** The language they are in, so they hyphenate as their own language does. */
  lang: string;
  /** Whether these are the reader's own words or the fixture's. */
  own: boolean;
}

/** The fixture, in whatever language the interface is speaking. Its own
 * language is the interface's, since it is the interface's own prose. */
function fixtureProof(w: Words): Proof {
  return {
    paragraphs: [
      `${w.t("settings.proof.opening")}${w.t("settings.proof.marked")}.`,
      w.t("settings.proof.second"),
    ],
    lang: w.lang,
    own: false,
  };
}

/** The page the reader is on, fetched so the proof can be set in their own
 * words. A book that will not give them up — a scanned PDF has no prose at all
 * — leaves the fixture standing. */
function usePageProof(w: Words, bookId: string | null): Proof {
  const fixture = useMemo(() => fixtureProof(w), [w]);
  const [proof, setProof] = useState<Proof>(fixture);

  useEffect(() => {
    if (!bookId) {
      setProof(fixture);
      return;
    }
    let live = true;
    void api()
      .then(async (engine) => {
        const manifest = await engine.openBook(bookId);
        const at = manifest.progress;
        const chapter = at ? at.chapter : 0;
        const html = await engine.chapterHtml(bookId, chapter);
        const paragraphs = passage(html, at ? at.offset : 0, PROOF_CHARS);
        if (!live || paragraphs.length === 0) return;
        setProof({ paragraphs, lang: manifest.meta.language ?? "en", own: true });
      })
      .catch(() => undefined);
    return () => {
      live = false;
    };
  }, [bookId, fixture]);

  return proof;
}

export interface SettingsProps {
  /** The book being read, so the proof is set in it and the way out leads back
   * to it. */
  bookId?: string | null;
  /** The language of that book, which decides the voices worth offering. */
  language?: string | null;
  /** Overrides the default way out, for a host that shows this as a page. */
  onClose?: () => void;
}

export function Settings({ bookId = null, language = null, onClose }: SettingsProps) {
  const { go, settings, update } = useShell();
  /* The sheet is where the language is chosen, so it is also where the choice
   * is applied: `chooseLang` notifies every component holding `useLang`, and
   * the whole interface — this sheet and the page behind it — re-renders at
   * once. Every other page of the application calls this too, so a reader who
   * never opens the sheet still gets the language they stored. */
  useLangSetting(settings.lang);
  const w = useLang();
  const { t } = w;
  const [tokens, setTokens] = useState<Tokens>(readTokens);
  const [tab, setTab] = useState<Tab>(openTab);
  const [system, setSystem] = useState<ResolvedStock>(() =>
    typeof window !== "undefined" && window.matchMedia("(prefers-color-scheme: dark)").matches
      ? "night"
      : "paper",
  );
  const [speaking, setSpeaking] = useState(false);
  const sheet = useRef<HTMLElement | null>(null);
  const proof = usePageProof(w, bookId);

  useEffect(() => {
    openTab = tab;
  }, [tab]);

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

  /* Escape puts the sheet down. It is taken in the capture phase and stopped
   * there: the page underneath is still listening, and one Escape must close
   * the sheet rather than also close the book behind it. */
  useEffect(() => {
    const onKey = (event: KeyboardEvent) => {
      if (event.key !== "Escape") return;
      event.preventDefault();
      event.stopPropagation();
      leave();
    };
    window.addEventListener("keydown", onKey, { capture: true });
    return () => window.removeEventListener("keydown", onKey, { capture: true });
  }, [leave]);

  // The sheet is what the reader is now working in, so it is where the keyboard
  // is. Without this the arrow keys would still be turning pages behind it.
  useEffect(() => {
    sheet.current?.focus({ preventScroll: true });
  }, []);

  /* Tell the page underneath that a sheet is down. A reading page gives up the
   * sheet's width and re-sets itself into the paper still showing; without it
   * the sheet lands halfway across the recto and leaves a column of clipped
   * line ends against its edge. It is also the point of setting the type from
   * a sheet rather than from a screen of its own: what is proofed is the
   * reader's own page, whole and at its own measure.
   *
   * How wide that is belongs to settings.css, where the sheet's width is
   * declared; this says only which sheet is down. */
  useEffect(() => {
    const root = document.documentElement;
    root.dataset.sheet = "settings";
    return () => {
      delete root.dataset.sheet;
    };
  }, []);

  useEffect(() => {
    return () => {
      if (typeof window !== "undefined" && "speechSynthesis" in window) {
        window.speechSynthesis.cancel();
      }
    };
  }, []);

  const languages = useMemo(() => {
    const tags = [
      typeof navigator === "undefined" ? "" : navigator.language,
      language ?? "",
      proof.own ? proof.lang : "",
    ];
    return tags
      .map((tag) => tag.toLowerCase().split("-")[0] ?? "")
      .filter((tag, index, list) => tag.length > 0 && list.indexOf(tag) === index);
  }, [language, proof]);
  const voices = useVoices(languages);
  const rendering = useNarrationVoices();

  /* The voice a whole book is rendered in, which is a different question from
   * the voice this Mac speaks with as the reader follows along: one is a file
   * made once and kept, the other is the synthesiser in the webview. They are
   * two settings in types.ts for that reason and two rows here. */
  const renderingOptions = useMemo<Option<string | null>[]>(() => {
    const options: Option<string | null>[] = [
      { value: null, label: t("settings.voice.best") },
      ...rendering.map((voice) => ({ value: voice.id, label: voiceName(w, voice) })),
    ];
    // A voice chosen on another machine, or one whose key has since been taken
    // away, still shows as the one in use rather than reading as the default.
    const chosen = settings.voice;
    if (chosen && !options.some((option) => option.value === chosen)) {
      options.push({ value: chosen, label: chosen });
    }
    return options;
  }, [rendering, settings.voice, w, t]);

  const voiceOptions = useMemo<Option<string | null>[]>(() => {
    const options: Option<string | null>[] = [
      { value: null, label: t("settings.voice.system") },
      ...voices.map((voice) => ({ value: voice.voiceURI as string | null, label: voice.name })),
    ];
    // A voice chosen for another language, or on another machine, still has to
    // show as the one in use rather than silently reading as the default.
    const chosen = settings.speechVoice;
    if (chosen && !options.some((option) => option.value === chosen)) {
      options.push({ value: chosen, label: chosen });
    }
    return options;
  }, [voices, settings.speechVoice, t]);

  /* Every language the service takes, by name, in the reader's own language,
   * and in that language's alphabetical order. A tag already chosen that the
   * list does not carry is added to it rather than silently reading as
   * whatever happens to be first. */
  const languageOptions = useMemo<Option<string>[]>(() => {
    const tags = TRANSLATE_INTO.includes(settings.translateTo)
      ? TRANSLATE_INTO
      : [...TRANSLATE_INTO, settings.translateTo];
    const options = tags.map((tag) => ({ value: tag, label: nameOfLanguage(w, tag) }));
    try {
      const order = new Intl.Collator(w.tag, { sensitivity: "base" });
      options.sort((a, b) => order.compare(a.label, b.label));
    } catch {
      options.sort((a, b) => (a.label < b.label ? -1 : a.label > b.label ? 1 : 0));
    }
    return options;
  }, [settings.translateTo, w]);

  /* The languages the interface itself speaks, each written in its own — a
   * reader looking for their language is looking for the word they call it by,
   * not for what English calls it. The fourth option follows the system, and it
   * is the one thing in the set that has to be said in the language the reader
   * is presently being spoken to in. */
  const langOptions = useMemo<Option<Lang | null>[]>(
    () => [
      ...LANGS.map((one) => ({ value: one.key as Lang | null, label: one.endonym })),
      { value: null, label: t("settings.lang.system") },
    ],
    [t],
  );

  const stockItems = useMemo<SpecimenItem<Stock>[]>(
    () =>
      STOCKS.map((stock) => ({
        key: stock.key,
        name: t(`stock.${stock.key}`),
        note:
          stock.key === "auto"
            ? t("settings.paper.automatic", { stock: t(`stock.${system}`) })
            : t(`stock.${stock.key}.note`),
      })),
    [system, t],
  );

  const faceItems = useMemo<SpecimenItem<Face>[]>(
    () =>
      FACES.map((face) => ({
        key: face.key,
        // A face's name is the founder's and is the same in every language; the
        // line under it is not.
        name: face.name,
        note: t(`face.${face.key}.note`),
      })),
    [t],
  );

  const inkOptions = useMemo<Option<MarkerInk>[]>(
    () => INKS.map((ink) => ({ value: ink.key, label: t(`ink.${ink.key}`) })),
    [t],
  );

  const readAloud = () => {
    if (typeof window === "undefined" || !("speechSynthesis" in window)) return;
    const synth = window.speechSynthesis;
    synth.cancel();
    if (speaking) {
      setSpeaking(false);
      return;
    }
    const utterance = new SpeechSynthesisUtterance(proof.paragraphs.join(" "));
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
    "--paragraph-indent": settings.paragraphSpace === 0 ? "calc(var(--baseline) * 2)" : "0",
  } as CSSProperties;

  /** The three lines of a specimen: the stock's ink, its mark, its muted ink.
   * Kept short enough to sit on one line at the size prose is set in. */
  const specimenLines = [
    t("settings.specimen.first"),
    t("settings.specimen.second"),
    t("settings.specimen.third"),
  ];

  const lines = (mark: (line: string) => ReactNode, muted?: CSSProperties) =>
    specimenLines.map((line, index) => (
      <span
        className="specimen__line"
        key={index}
        style={index === specimenLines.length - 1 ? muted : undefined}
      >
        {index === SPECIMEN_MARKED ? mark(line) : line}
      </span>
    ));

  return (
    /* The sheet covers part of the window and the rest of the page stays in
     * view beside it. This catches what falls outside the sheet: a click there
     * puts it down, and nothing else on the page hears the click, or a page
     * would turn under the sheet as it closed. */
    <div
      className="settings"
      role="presentation"
      onPointerDown={(event) => {
        event.stopPropagation();
        if (event.target === event.currentTarget) leave();
      }}
      onPointerUp={(event) => event.stopPropagation()}
      onClick={(event) => event.stopPropagation()}
    >
      <section
        className="settings__sheet"
        role="dialog"
        aria-modal="true"
        aria-label={t("nav.settings")}
        tabIndex={-1}
        ref={sheet}
        // The page behind binds the arrow keys, the space bar and Command-K.
        // Nothing typed into the sheet belongs to the page behind it.
        onKeyDown={(event) => event.stopPropagation()}
      >
        <div className="settings__head">
          <h1 className="furniture settings__title">{t("settings.title")}</h1>
          <Button tone="quiet" onClick={leave}>
            {t("action.close")}
          </Button>
        </div>

        {/* The five groups. Chips, because that is what a choice among several
          * looks like everywhere else in the application now, and a tab is a
          * choice among several. DESIGN §6b. */}
        <div className="settings__tabs">
          <Choice<Tab>
            label={t("settings.groups")}
            value={tab}
            options={chipsOf(w, TABS)}
            onChange={setTab}
          />
        </div>

        {/* Set with whatever is currently chosen, in the reader's own words
          * where there is a book open. The measure is not shown here — the
          * sheet is narrower than a page and would misreport it. It is shown
          * on the page behind, which is the whole reason the sheet is a sheet. */}
        <div className="settings__proof" lang={proof.lang} style={proofStyle} data-ink={settings.ink}>
          {proof.paragraphs.map((paragraph, index) => (
            <p className="settings__paragraph" key={`${index}:${paragraph.slice(0, 24)}`}>
              {index === 0 && !proof.own ? (
                <>
                  {t("settings.proof.opening")}
                  <span className="settings__mark">{t("settings.proof.marked")}</span>.
                </>
              ) : (
                paragraph
              )}
            </p>
          ))}
        </div>

        <div className="settings__panel" role="group" aria-label={t(TAB_NAMES[tab])}>
          {tab === "paper" && (
            <SpecimenGroup<Stock>
              label={t("settings.paperStock")}
              className="specimens"
              items={stockItems}
              value={settings.stock}
              onChange={(stock) => update({ stock })}
              render={(item, chosen) => {
                const palette =
                  tokens.stocks[item.key === "auto" ? system : (item.key as ResolvedStock)];
                return (
                  <span
                    className="specimen__block"
                    data-chosen={chosen || undefined}
                    style={
                      palette
                        ? { background: palette.paper, color: palette.ink }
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
          )}

          {tab === "type" && (
            <>
              <SpecimenGroup<Face>
                label={t("settings.readingFace")}
                className="specimens specimens--faces"
                items={faceItems}
                value={settings.face}
                onChange={(face) => update({ face })}
                styleFor={(item) => ({ fontFamily: tokens.faces[item.key] })}
                render={() => (
                  <span className="specimen__block specimen__block--face">
                    <span className="specimen__line">
                      {t("settings.faceLine.opening")}
                      <span className="settings__mark">{t("settings.faceLine.marked")}</span>
                      {t("settings.faceLine.closing")}
                    </span>
                  </span>
                )}
              />
              <Group>
                <Setting label={t("settings.size")} note={t("settings.size.note")}>
                  <Stepper
                    label={t("settings.size")}
                    value={settings.size}
                    min={SIZE.min}
                    max={SIZE.max}
                    step={SIZE.step}
                    unit={t("unit.px")}
                    less={t("action.smaller")}
                    more={t("action.larger")}
                    format={(value) => w.number(value)}
                    describe={(value) => t("unit.pixels", { count: value })}
                    onChange={(size) => update({ size })}
                  />
                </Setting>
                <Setting label={t("settings.measure")} note={t("settings.measure.note")}>
                  <Stepper
                    label={t("settings.measure")}
                    value={settings.measure}
                    min={MEASURE.min}
                    max={MEASURE.max}
                    step={MEASURE.step}
                    less={t("action.narrower")}
                    more={t("action.wider")}
                    format={(value) => w.number(value)}
                    describe={(value) => t("unit.characters", { count: value })}
                    onChange={(measure) => update({ measure })}
                  />
                </Setting>
                <Setting label={t("settings.leading")} note={t("settings.leading.note")}>
                  <Stepper
                    label={t("settings.leading")}
                    value={settings.leading}
                    min={LEADING.min}
                    max={LEADING.max}
                    step={LEADING.step}
                    less={t("action.tighter")}
                    more={t("action.looser")}
                    format={(value) => decimals(w, value)}
                    describe={(value) => t("unit.timesTheSize", { times: decimals(w, value) })}
                    onChange={(leading) => update({ leading })}
                  />
                </Setting>
                <Pick<number>
                  label={t("settings.paragraphSpace")}
                  note={t("settings.paragraphSpace.note")}
                  value={settings.paragraphSpace}
                  options={chipsOf(w, PARAGRAPH_SPACES)}
                  onChange={(paragraphSpace) => update({ paragraphSpace })}
                />
              </Group>
            </>
          )}

          {tab === "setting" && (
            <Group note={t("settings.setting.note")}>
              <Setting label={t("settings.justified")} note={t("settings.justified.note")}>
                <Toggle
                  label={t("settings.justified")}
                  checked={settings.justified}
                  words={[t("settings.justified.ragged"), t("settings.justified.flush")]}
                  onChange={(justified) => update({ justified })}
                />
              </Setting>
              <Setting label={t("settings.hyphenated")} note={t("settings.hyphenated.note")}>
                <Toggle
                  label={t("settings.hyphenated")}
                  checked={settings.hyphenate}
                  words={[t("settings.hyphenated.whole"), t("settings.hyphenated.broken")]}
                  onChange={(hyphenate) => update({ hyphenate })}
                />
              </Setting>
            </Group>
          )}

          {tab === "reading" && (
            <Group>
              <Pick<Flow>
                label={t("settings.flow")}
                note={t("settings.flow.note")}
                value={settings.flow}
                options={chipsOf(w, FLOWS)}
                onChange={(flow) => update({ flow })}
              />
              <Setting label={t("settings.spread")} note={t("settings.spread.note")}>
                <Toggle
                  label={t("settings.spread")}
                  checked={settings.spread}
                  words={[t("settings.spread.one"), t("settings.spread.two")]}
                  onChange={(spread) => update({ spread })}
                />
              </Setting>
              <Setting label={t("contents.name")} note={t("settings.contents.note")}>
                <Toggle
                  label={t("contents.name")}
                  checked={settings.contents}
                  words={[t("settings.contents.away"), t("settings.contents.edge")]}
                  onChange={(contents) => update({ contents })}
                />
              </Setting>
              <Pick<NotesPlacement>
                label={t("settings.notes")}
                note={t("settings.notes.note")}
                value={settings.notes}
                options={chipsOf(w, NOTES)}
                onChange={(notes) => update({ notes })}
              />
              <Setting label={t("settings.clickToTurn")}>
                <Toggle
                  label={t("settings.clickToTurn")}
                  checked={settings.clickToTurn}
                  words={[t("settings.never"), t("settings.clickToTurn.thirds")]}
                  onChange={(clickToTurn) => update({ clickToTurn })}
                />
              </Setting>
              <Setting label={t("settings.hideChrome")}>
                <Toggle
                  label={t("settings.hideChrome")}
                  checked={settings.hideChrome}
                  words={[t("settings.never"), t("settings.hideChrome.reading")]}
                  onChange={(hideChrome) => update({ hideChrome })}
                />
              </Setting>
              <Pick<MarkerInk>
                label={t("settings.ink")}
                note={t("settings.ink.note")}
                value={settings.ink}
                options={inkOptions}
                onChange={(ink) => update({ ink })}
              />
              <Pick<string>
                label={t("settings.translateTo")}
                note={t("settings.translateTo.note")}
                value={settings.translateTo}
                options={languageOptions}
                onChange={(translateTo) => update({ translateTo })}
              />
              {/* The language the interface itself speaks. Changing it re-writes
                * every word on this sheet and on the page behind it at once. */}
              <Pick<Lang | null>
                label={t("settings.lang")}
                note={t("settings.lang.note")}
                value={settings.lang}
                options={langOptions}
                onChange={(lang) => update({ lang })}
              />
            </Group>
          )}

          {/* Two voices and the preparation they share.
            *
            * The first group is the synthesiser in the window, which speaks a
            * book as the reader follows it. The second belongs to a book
            * rendered to audio in the studio: which voice it is read in, and
            * how the text is prepared for it — what a footnote does to a
            * reading, and the three silences.
            *
            * The silences are here rather than in the studio because they are
            * the reader's own ear and hold for every book, which is what this
            * sheet is for; the studio decides one book at a time. */}
          {tab === "speech" && (
            <>
              <Group title={t("settings.speech.readAlong")}>
                <Setting label={t("settings.rate")} note={t("settings.rate.note")}>
                  <Stepper
                    label={t("settings.rate")}
                    value={settings.speechRate}
                    min={SPEECH_RATE.min}
                    max={SPEECH_RATE.max}
                    step={SPEECH_RATE.step}
                    less={t("action.slower")}
                    more={t("action.faster")}
                    format={(value) => w.number(value)}
                    describe={(value) => t("unit.wordsAMinute", { count: value })}
                    onChange={(speechRate) => update({ speechRate })}
                  />
                </Setting>
                <Pick<string | null>
                  label={t("settings.speakingVoice")}
                  note={t(
                    voices.length > 0
                      ? "settings.speakingVoice.some"
                      : "settings.speakingVoice.none",
                  )}
                  value={settings.speechVoice}
                  options={voiceOptions}
                  onChange={(speechVoice) => update({ speechVoice })}
                />
                <Setting label={t("settings.hearParagraph")}>
                  <Button tone="secondary" onClick={readAloud}>
                    {t(speaking ? "action.stop" : "settings.readItAloud")}
                  </Button>
                </Setting>
              </Group>

              <Group title={t("settings.speech.rendered")}>
                <Pick<string | null>
                  label={t("settings.narrationVoice")}
                  note={t(
                    rendering.length > 0
                      ? "settings.narrationVoice.some"
                      : "settings.narrationVoice.none",
                  )}
                  value={settings.voice}
                  options={renderingOptions}
                  onChange={(voice) => update({ voice })}
                />
                <Pick<FootnoteSpeech>
                  label={t("settings.footnotes")}
                  note={t("settings.footnotes.note")}
                  value={settings.footnoteSpeech}
                  options={chipsOf(w, FOOTNOTES)}
                  onChange={(footnoteSpeech) => update({ footnoteSpeech })}
                />
                <Setting
                  label={t("settings.pauseSentence")}
                  note={t("settings.pauseSentence.note")}
                >
                  <Stepper
                    label={t("settings.pauseSentence")}
                    value={settings.pauseSentence}
                    min={PAUSE_SENTENCE.min}
                    max={PAUSE_SENTENCE.max}
                    step={PAUSE_SENTENCE.step}
                    less={t("action.shorter")}
                    more={t("action.longer")}
                    format={(value) => silence(w, value)}
                    describe={(value) => spokenSilence(w, value)}
                    onChange={(pauseSentence) => update({ pauseSentence })}
                  />
                </Setting>
                <Setting
                  label={t("settings.pauseParagraph")}
                  note={t("settings.pauseParagraph.note")}
                >
                  <Stepper
                    label={t("settings.pauseParagraph")}
                    value={settings.pauseParagraph}
                    min={PAUSE_PARAGRAPH.min}
                    max={PAUSE_PARAGRAPH.max}
                    step={PAUSE_PARAGRAPH.step}
                    less={t("action.shorter")}
                    more={t("action.longer")}
                    format={(value) => silence(w, value)}
                    describe={(value) => spokenSilence(w, value)}
                    onChange={(pauseParagraph) => update({ pauseParagraph })}
                  />
                </Setting>
                <Setting
                  label={t("settings.pauseSection")}
                  note={t("settings.pauseSection.note")}
                >
                  <Stepper
                    label={t("settings.pauseSection")}
                    value={settings.pauseSection}
                    min={PAUSE_SECTION.min}
                    max={PAUSE_SECTION.max}
                    step={PAUSE_SECTION.step}
                    less={t("action.shorter")}
                    more={t("action.longer")}
                    format={(value) => silence(w, value)}
                    describe={(value) => spokenSilence(w, value)}
                    onChange={(pauseSection) => update({ pauseSection })}
                  />
                </Setting>
              </Group>
            </>
          )}
        </div>

        <p className="settings__foot">{t("settings.foot")}</p>
      </section>
    </div>
  );
}

/** A language by name, in the language the interface is speaking. The tag
 * itself where the system will not name it — better a code than a blank. */
function nameOfLanguage(w: Words, tag: string): string {
  try {
    return new Intl.DisplayNames(w.tag, { type: "language" }).of(tag) ?? tag;
  } catch {
    return tag;
  }
}

/** A figure to two places, with the language's own decimal mark: 1.63 in
 * English, 1,63 in German and Russian. */
function decimals(w: Words, value: number): string {
  try {
    return new Intl.NumberFormat(w.tag, {
      minimumFractionDigits: 2,
      maximumFractionDigits: 2,
    }).format(value);
  } catch {
    return value.toFixed(2);
  }
}

/* The passage the reader is on, taken out of the chapter's own markup.
 *
 * Positions everywhere else in the product are character offsets into the
 * concatenated text of a chapter, which is what the reading surfaces measure
 * in. Counting the same way over the block elements is within a character or
 * two of that — block boundaries carry no text of their own — and a proof that
 * begins a word early is a proof that begins where the reader is reading. */
function passage(html: string, offset: number, budget: number): string[] {
  if (!html) return [];
  let doc: Document;
  try {
    doc = document.implementation.createHTMLDocument("");
    doc.body.innerHTML = html;
  } catch {
    return [];
  }

  const blocks = Array.from(
    doc.body.querySelectorAll<HTMLElement>("p, h1, h2, h3, h4, h5, h6, li, blockquote, pre"),
  )
    .filter((block) => block.querySelector("p, li, blockquote, pre") === null)
    .map((block) => (block.textContent ?? "").replace(/\s+/g, " ").trim())
    .filter((text) => text.length > 0);
  if (blocks.length === 0) {
    const whole = (doc.body.textContent ?? "").replace(/\s+/g, " ").trim();
    return whole ? [whole.slice(offset, offset + budget)] : [];
  }

  let seen = 0;
  let start = blocks.length - 1;
  let into = 0;
  for (let index = 0; index < blocks.length; index++) {
    const length = (blocks[index] ?? "").length;
    if (seen + length > offset) {
      start = index;
      into = Math.max(0, offset - seen);
      break;
    }
    seen += length;
  }

  const taken: string[] = [];
  let room = budget;
  for (let index = start; index < blocks.length && room > 0; index++) {
    const text = index === start ? (blocks[index] ?? "").slice(into) : (blocks[index] ?? "");
    if (!text) continue;
    taken.push(text.length > room ? `${cut(text, room)}…` : text);
    room -= text.length;
  }
  return taken;
}

/** Cut a run of prose at the last word that fits. */
function cut(text: string, room: number): string {
  const held = text.slice(0, room);
  const space = held.lastIndexOf(" ");
  return (space > room / 2 ? held.slice(0, space) : held).trimEnd();
}
