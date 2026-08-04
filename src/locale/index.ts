/* Where the three catalogues are registered, and where the language is chosen.
 *
 * lib/i18n.ts is the machinery — plurals, quotation marks, the Intl
 * formatters, the fallback to English. This file is the wiring around it:
 *
 *  - It registers every catalogue that exists.
 *  - It picks the language from `settings.lang`, and from `systemLang()` when
 *    that is null, which is what "follows the system" means.
 *  - It tells anything that is listening when the language changes, so
 *    hooks/useLang.ts can re-render the tree.
 *  - In development it compares every catalogue against English and prints the
 *    difference. A key missing from a translation is the failure mode that
 *    ships: `t` falls back to English and the application looks finished.
 *
 * English is imported by name because it is the catalogue everything else is
 * measured against and the application cannot run without it. German and
 * Russian are picked up by pattern instead: they are written in their own
 * commits, and a static import of a file that is not there yet would stop the
 * build for everybody. As each one lands it is registered with no change to
 * this file. */

import type { Lang } from "../types";
import {
  keysOf,
  lang as chosenLang,
  register,
  setLang,
  systemLang,
  type Catalogue,
  type Message,
} from "../lib/i18n";
import { en } from "./en";

export { en };

/** Every language the interface speaks, English first. */
const LANGS: readonly Lang[] = ["en", "de", "ru"];

register("en", en);

/* ---- The catalogues that are not English --------------------------------- */

/** The modules beside this one that hold a translation. Eager, because a
 * catalogue is a few kilobytes of strings and the language may be needed on
 * the first frame; there is nothing to gain by fetching it later. */
/* The assertion is load-bearing, whatever the linter reads here: `glob` is
 * Vite's, its result is `unknown` per module, and without this the loop below
 * does not compile. Removing it is a change tsc rejects. */
// eslint-disable-next-line @typescript-eslint/no-unnecessary-type-assertion
const FOUND = import.meta.glob("./{de,ru}.ts", { eager: true }) as Record<
  string,
  Record<string, unknown>
>;

/** The language a module path names: `./ru.ts` is Russian. */
function langOfPath(path: string): Lang | null {
  const name = path.split("/").pop()?.replace(/\.tsx?$/, "") ?? "";
  return LANGS.find((one) => one === name) ?? null;
}

/** Whether a value is a catalogue: an object of strings, or of the plural
 * categories. Anything a module exports that is not one is not registered. */
function isCatalogue(value: unknown): value is Catalogue {
  if (typeof value !== "object" || value === null || Array.isArray(value)) return false;
  const entries = Object.values(value as Record<string, unknown>);
  if (entries.length === 0) return false;
  return entries.every((message) => isMessage(message));
}

function isMessage(value: unknown): value is Message {
  if (typeof value === "string") return true;
  if (typeof value !== "object" || value === null || Array.isArray(value)) return false;
  return Object.values(value as Record<string, unknown>).every(
    (one) => typeof one === "string",
  );
}

/** The catalogue a module carries, whatever it happens to have called it: a
 * default export, one named for the language, or the only object of messages
 * in the file. */
function catalogueIn(module: Record<string, unknown>): Catalogue | null {
  for (const value of Object.values(module)) {
    if (isCatalogue(value)) return value;
  }
  return null;
}

for (const [path, module] of Object.entries(FOUND)) {
  const which = langOfPath(path);
  if (!which || which === "en") continue;
  const catalogue = catalogueIn(module);
  if (catalogue) register(which, catalogue);
}

/* ---- Choosing the language ----------------------------------------------- */

const listeners = new Set<() => void>();

/** Bumped on every change, so React has something to compare. */
let version = 0;

/** Whether the language has been settled once. Until it has, the document
 * element carries no `lang` attribute and nothing has been chosen. */
let settled = false;

/**
 * Speak `chosen`, or — where the reader has chosen nothing — whatever the
 * system asks for. This is the only place the interface's language is set.
 *
 * Returns the language actually in use, which is what a caller wants to store
 * or show.
 */
export function chooseLang(chosen: Lang | null): Lang {
  const wanted = chosen ?? systemLang();
  if (settled && wanted === chosenLang()) return wanted;
  settled = true;
  setLang(wanted);
  version += 1;
  for (const listener of [...listeners]) listener();
  return wanted;
}

/** The language in use. */
export function lang(): Lang {
  return chosenLang();
}

/** Told whenever the language changes. Returns the way to stop listening. */
export function onLangChange(listener: () => void): () => void {
  listeners.add(listener);
  return () => {
    listeners.delete(listener);
  };
}

/** A value that changes when the language does, for React to hold on to. */
export function langVersion(): number {
  return version;
}

/* Follow the system until the stored settings arrive and say otherwise. A
 * reader whose settings name a language sees one frame of the system's before
 * the shell calls `chooseLang` again, which is the same frame the library
 * itself takes to arrive. */
chooseLang(null);

/* ---- Keeping the catalogues honest --------------------------------------- */

export interface Difference {
  lang: Lang;
  /** Keys English carries and this catalogue does not. */
  missing: string[];
  /** Keys this catalogue carries and English does not. */
  extra: string[];
}

/**
 * Every catalogue compared against English, key for key.
 *
 * A catalogue that has not been written yet is not reported: it does not exist,
 * `t` falls back to English for all of it, and printing four hundred missing
 * keys for a language nobody has started is noise. A catalogue that exists and
 * is short of a key is exactly what this is for.
 */
export function compareCatalogues(): Difference[] {
  const english = new Set(keysOf("en"));
  const found: Difference[] = [];
  for (const which of LANGS) {
    if (which === "en") continue;
    const theirs = keysOf(which);
    if (theirs.length === 0) continue;
    const held = new Set(theirs);
    found.push({
      lang: which,
      missing: [...english].filter((key) => !held.has(key)).sort(),
      extra: theirs.filter((key) => !english.has(key)),
    });
  }
  return found;
}

/** The same comparison, printed. Says nothing at all when every catalogue
 * agrees, because a check that talks when it passes is a check that is
 * scrolled past when it fails. */
export function reportCatalogues(): void {
  for (const { lang: which, missing, extra } of compareCatalogues()) {
    if (missing.length === 0 && extra.length === 0) continue;
    if (missing.length > 0) {
      console.warn(`${which} is missing ${missing.length} keys English has:`, missing);
    }
    if (extra.length > 0) {
      console.warn(`${which} carries ${extra.length} keys English does not:`, extra);
    }
  }
}

/* Once, while developing. There is no test runner in this project, so the
 * comparison runs where the catalogues are loaded and prints to the console the
 * developer already has open. It costs one pass over a few hundred strings and
 * is dropped from the production bundle with the branch. */
if (import.meta.env.DEV) reportCatalogues();
