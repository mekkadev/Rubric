/* The hook a component reaches for when it needs words.
 *
 * `const { t } = useLang()` and then `t("library.empty")`. Everything a
 * component might have formatted by hand comes with it — numbers, percentages,
 * dates, durations, the language's own quotation marks — because a template
 * that pastes a figure into a sentence is wrong in every language but the one
 * it was written in.
 *
 * It re-renders when the language changes. `chooseLang` in src/locale is the
 * only thing that changes it, and everything holding this hook is told through
 * `useSyncExternalStore`; nothing has to be lifted into a context or threaded
 * through props. The catalogues themselves are module state, which is what they
 * are — a translation is not something one part of the tree has and another
 * does not. */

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
 * the store is that module and the snapshot is its version. Both are the same
 * function on the server, where there is no subscription and nothing changes. */
function subscribe(listener: () => void): () => void {
  return onLangChange(listener);
}

/**
 * The words, and a re-render whenever the language changes.
 *
 * Everything it returns is rebuilt only when the language does, so a component
 * may hold `t` in a dependency array without re-running its effects on every
 * render.
 */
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
    // `version` is the whole of the dependency: the helpers all read the
    // current language when they are called, and the language is what changed.
    [version, speaking],
  );
}

/**
 * Follow `settings.lang`, which is null when the reader has chosen nothing and
 * the system is to be followed instead.
 *
 * Called once, by the shell that owns the settings. Every other component just
 * calls `useLang`.
 */
export function useLangSetting(chosen: Lang | null): Lang {
  useEffect(() => {
    chooseLang(chosen);
  }, [chosen]);

  // Read after the effect through the same store, so the first render of the
  // tree and every later one agree on what is being spoken.
  return useLang().lang;
}
