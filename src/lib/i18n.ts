/* Three languages, and the machinery to keep them honest.
 *
 * The rules that matter, because getting them wrong is what makes software read
 * as translated rather than as written:
 *
 *  - Plurals go through Intl.PluralRules. Russian has four categories (one,
 *    few, many, other) and German two; writing `n === 1 ? a : b` is wrong in
 *    Russian for 2, 3, 4, 22 and every number ending in them.
 *  - Quotation marks are the language's own: "…" in English, „…" in German,
 *    «…» in Russian.
 *  - Numbers, dates and durations go through Intl, never through a template.
 *  - Nothing is assembled from fragments. A sentence is one key, because word
 *    order is not shared between these three languages — German puts the verb
 *    at the end of a subordinate clause and Russian has no articles at all.
 *  - A key that is missing in a translation falls back to English rather than
 *    showing the key, and says so once in the console. */

import type { Lang } from "../types";

export type Params = Record<string, string | number>;

/** A message is a string, or one string per plural category. */
export type Message = string | Partial<Record<Intl.LDMLPluralRule, string>>;

export type Catalogue = Record<string, Message>;

const CATALOGUES: Partial<Record<Lang, Catalogue>> = {};
let current: Lang = "en";
const missing = new Set<string>();

/** BCP-47 tag for Intl, and for the `lang` attribute on the document. */
export function tag(lang: Lang): string {
  return { en: "en-GB", de: "de-DE", ru: "ru-RU" }[lang];
}

export function register(lang: Lang, catalogue: Catalogue): void {
  CATALOGUES[lang] = catalogue;
}

export function setLang(lang: Lang): void {
  current = lang;
  if (typeof document !== "undefined") document.documentElement.lang = tag(lang);
}

export function lang(): Lang {
  return current;
}

/** What the system asks for, when the reader has not chosen. */
export function systemLang(): Lang {
  if (typeof navigator === "undefined") return "en";
  for (const candidate of navigator.languages ?? [navigator.language]) {
    const primary = candidate.toLowerCase().split("-")[0];
    if (primary === "ru" || primary === "de" || primary === "en") return primary;
  }
  return "en";
}

/**
 * A message, in the current language.
 *
 * `count` is special: when present it selects the plural category and is also
 * available to the template as `{count}`, already formatted for the locale.
 */
export function t(key: string, params?: Params): string {
  const message = lookup(key);
  if (message === undefined) {
    if (!missing.has(key)) {
      missing.add(key);
      console.warn(`no message for ${key} in ${current}`);
    }
    return key;
  }
  const text = select(message, params?.count);
  return fill(text, params);
}

function lookup(key: string): Message | undefined {
  return CATALOGUES[current]?.[key] ?? CATALOGUES.en?.[key];
}

function select(message: Message, count: unknown): string {
  if (typeof message === "string") return message;
  if (typeof count !== "number") return message.other ?? "";
  const rule = new Intl.PluralRules(tag(current)).select(count);
  return message[rule] ?? message.other ?? "";
}

function fill(text: string, params?: Params): string {
  if (!params) return text;
  return text.replace(/\{(\w+)\}/g, (whole, name: string) => {
    const value = params[name];
    if (value === undefined) return whole;
    return typeof value === "number" ? number(value) : value;
  });
}

/* ---- Formatting, all of it through Intl ---------------------------------- */

export function number(value: number): string {
  return new Intl.NumberFormat(tag(current)).format(value);
}

/** A count of words, rounded the way a reader would say it. */
export function approximate(value: number): string {
  if (value < 1_000) return number(Math.round(value / 100) * 100);
  return number(Math.round(value / 1_000) * 1_000);
}

export function percent(fraction: number): string {
  return new Intl.NumberFormat(tag(current), {
    style: "percent",
    maximumFractionDigits: 0,
  }).format(fraction);
}

export function date(unixSeconds: number): string {
  return new Intl.DateTimeFormat(tag(current), {
    day: "numeric",
    month: "long",
    year: "numeric",
  }).format(new Date(unixSeconds * 1000));
}

export function month(unixSeconds: number): string {
  return new Intl.DateTimeFormat(tag(current), { month: "long", year: "numeric" }).format(
    new Date(unixSeconds * 1000),
  );
}

/**
 * A duration a person would say out loud: "2 hours 22 minutes", "2 Stunden
 * 22 Minuten", "2 часа 22 минуты". Built from the plural messages rather than
 * from Intl.DurationFormat, which is not everywhere yet and which cannot be
 * asked to drop a zero component.
 */
export function duration(seconds: number): string {
  const total = Math.max(0, Math.round(seconds));
  const hours = Math.floor(total / 3600);
  const minutes = Math.floor((total % 3600) / 60);
  if (hours > 0 && minutes > 0) {
    return t("duration.hoursMinutes", { hours, minutes, count: hours });
  }
  if (hours > 0) return t("duration.hours", { count: hours, hours });
  if (minutes > 0) return t("duration.minutes", { count: minutes, minutes });
  return t("duration.seconds", { count: total, seconds: total });
}

/** The language's own quotation marks, for text the product itself quotes. */
export function quote(inner: string): string {
  const marks: Record<Lang, [string, string]> = {
    en: ["“", "”"],
    de: ["„", "“"],
    ru: ["«", "»"],
  };
  const [open, close] = marks[current];
  return `${open}${inner}${close}`;
}

/** Every key a catalogue is expected to carry, for the test that compares them. */
export function keysOf(lang: Lang): string[] {
  return Object.keys(CATALOGUES[lang] ?? {}).sort();
}
