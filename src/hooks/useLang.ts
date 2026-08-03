/* `const { t } = useLang()`, plus every formatter a component might otherwise
 * have written by hand.
 *
 * `chooseLang` in src/locale is the only thing that changes the language, and
 * everything holding this hook is told through `useSyncExternalStore` — nothing
 * is lifted into a context or threaded through props. */

import { useEffect, useMemo, useSyncExternalStore } from "react";
import type { Lang } from "../types";
import {
  approximate,
  date,
  duration,
  month,
  number,
  percent,
  quote,
  t as translate,
  tag,
  type Params,
} from "../lib/i18n";
import { chooseLang, lang as currentLang, langVersion, onLangChange } from "../locale";

export interface Words {
  /** The language in use. */
  lang: Lang;
  /** Its BCP-47 tag, for anything that has to ask Intl itself. */
  tag: string;
  /** A message, in the current language. `count` selects the plural. */
  t: (key: string, params?: Params) => string;
  /** A figure, grouped as this language groups figures. */
  number: (value: number) => string;
  /** A count of words, rounded the way a reader would say it. */
  approximate: (value: number) => string;
  /** A share, 0–1, as a percentage. */
  percent: (fraction: number) => string;
  /** A day, in full. */
  date: (unixSeconds: number) => string;
  /** A month and its year. */
  month: (unixSeconds: number) => string;
  /** A length of time, said the way a person says it out loud. */
  duration: (seconds: number) => string;
  /** Text the product itself quotes, in this language's own marks. */
  quote: (inner: string) => string;
}

/* The catalogues and the current language are module state in src/locale, so
 * the store is that module and the snapshot is its version. */
function subscribe(listener: () => void): () => void {
  return onLangChange(listener);
}

/** The words, and a re-render whenever the language changes. Everything it
 * returns is rebuilt only when the language is, so `t` may be held in a
 * dependency array. */
export function useLang(): Words {
  const version = useSyncExternalStore(subscribe, langVersion, langVersion);
  const speaking = currentLang();

  return useMemo<Words>(
    () => ({
      lang: speaking,
      tag: tag(speaking),
      t: (key: string, params?: Params) => translate(key, params),
      number,
      approximate,
      percent,
      date,
      month,
      duration,
      quote,
    }),
    // `version` is the whole of the dependency: the helpers read the current
    // language when they are called.
    [version, speaking],
  );
}

/** Follow `settings.lang`, null meaning follow the system. Called by whichever
 * page is in front; every other component just calls `useLang`. */
export function useLangSetting(chosen: Lang | null): Lang {
  useEffect(() => {
    chooseLang(chosen);
  }, [chosen]);

  // Read back through the same store, so the first render and every later one
  // agree on what is being spoken.
  return useLang().lang;
}
