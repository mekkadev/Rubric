import { beforeEach, describe, expect, it, vi } from "vitest";

import { de } from "../locale/de";
import { en } from "../locale/en";
import { ru } from "../locale/ru";
import type { Lang } from "../types";
import {
  approximate,
  duration,
  keysOf,
  lang,
  number,
  percent,
  quote,
  register,
  setLang,
  t,
  tag,
  type Catalogue,
  type Message,
} from "./i18n";

const CATALOGUES: Record<Lang, Catalogue> = { en, de, ru };

beforeEach(() => {
  for (const [which, catalogue] of Object.entries(CATALOGUES)) {
    register(which as Lang, catalogue);
  }
  setLang("en");
});

/** The names in `{braces}` a message expects, as a sorted list. */
function placeholders(message: Message | undefined): string[] {
  if (message === undefined) return [];
  const texts = typeof message === "string" ? [message] : Object.values(message);
  const found = new Set<string>();
  for (const text of texts) {
    for (const [, name] of (text ?? "").matchAll(/\{(\w+)\}/g)) {
      if (name !== undefined) found.add(name);
    }
  }
  return [...found].sort();
}

describe("the catalogues", () => {
  it("carry the same keys in every language", () => {
    const english = keysOf("en");
    expect(english.length).toBeGreaterThan(100);
    for (const which of ["de", "ru"] as const) {
      // A key missing here is not a crash: it silently falls back to English,
      // so only a test can find it.
      expect(keysOf(which), `${which} differs from en`).toEqual(english);
    }
  });

  it("substitute the same names as the english they translate", () => {
    for (const which of ["de", "ru"] as const) {
      for (const [key, message] of Object.entries(CATALOGUES[which])) {
        const wanted = placeholders(en[key]);
        // A placeholder typed wrong is printed to the reader verbatim, braces
        // and all, and nothing else goes wrong to give it away.
        expect(placeholders(message), `${which}: ${key}`).toEqual(wanted);
      }
    }
  });

  it("give russian all four plural categories wherever it counts", () => {
    for (const [key, message] of Object.entries(ru)) {
      if (typeof message === "string") continue;
      for (const category of ["one", "few", "many", "other"] as const) {
        expect(message[category], `ru: ${key} has no ${category}`).toBeTruthy();
      }
    }
  });

  it("give english and german the two categories they have", () => {
    for (const catalogue of [en, de]) {
      for (const [key, message] of Object.entries(catalogue)) {
        if (typeof message === "string") continue;
        expect(message.one, `${key} has no one`).toBeTruthy();
        expect(message.other, `${key} has no other`).toBeTruthy();
      }
    }
  });

  it("leave no message empty", () => {
    for (const which of ["en", "de", "ru"] as const) {
      for (const [key, message] of Object.entries(CATALOGUES[which])) {
        const texts = typeof message === "string" ? [message] : Object.values(message);
        for (const text of texts) {
          expect((text ?? "").trim(), `${which}: ${key}`).not.toBe("");
        }
      }
    }
  });
});

describe("plurals", () => {
  // The reason this module exists: `n === 1 ? a : b` is wrong in Russian for
  // 2, 3, 4, 22 and everything ending in them.
  it("pick the russian category by the last digits, not by one", () => {
    setLang("ru");
    const said = (count: number) => t("duration.minutes", { count, minutes: count });
    expect(said(1)).toContain("минута");
    expect(said(2)).toContain("минуты");
    expect(said(4)).toContain("минуты");
    expect(said(5)).toContain("минут");
    expect(said(11)).toContain("минут");
    expect(said(21)).toContain("минута");
    expect(said(22)).toContain("минуты");
    expect(said(25)).toContain("минут");
  });

  it("pick the german category by one", () => {
    setLang("de");
    expect(t("duration.minutes", { count: 1, minutes: 1 })).toContain("Minute");
    expect(t("duration.minutes", { count: 3, minutes: 3 })).toContain("Minuten");
  });
});

describe("duration", () => {
  it("drops the component that is zero", () => {
    setLang("en");
    expect(duration(3600)).not.toMatch(/0\s*min/i);
    expect(duration(120)).not.toMatch(/0\s*h/i);
  });

  it("says both when both are there", () => {
    setLang("en");
    const said = duration(2 * 3600 + 22 * 60);
    expect(said).toMatch(/2/);
    expect(said).toMatch(/22/);
  });

  it("never says a negative amount of time", () => {
    setLang("en");
    expect(duration(-500)).toBe(duration(0));
  });

  it("rounds rather than truncating to nothing", () => {
    setLang("en");
    expect(duration(0.4)).toBe(duration(0));
    expect(duration(59.6)).toBe(duration(60));
  });
});

describe("the language's own marks and numbers", () => {
  it("quotes the way the language quotes", () => {
    setLang("en");
    expect(quote("so")).toBe("“so”");
    setLang("de");
    expect(quote("so")).toBe("„so“");
    setLang("ru");
    expect(quote("so")).toBe("«so»");
  });

  it("groups digits the way the language groups them", () => {
    setLang("en");
    expect(number(27000)).toMatch(/27.000/);
    setLang("ru");
    // Russian groups with a space, not a comma; which space is Intl's business.
    expect(number(27000)).not.toContain(",");
  });

  it("rounds a word count the way a reader would say it", () => {
    setLang("en");
    expect(approximate(27_412)).toMatch(/27.000/);
    expect(approximate(432)).toMatch(/400/);
  });

  it("shows a percentage without decimals", () => {
    setLang("en");
    expect(percent(0.153)).toMatch(/^15\s*%$/);
  });
});

describe("falling back", () => {
  it("uses english when a language has not been registered", () => {
    register("de", {});
    setLang("de");
    expect(t("action.close")).toBe(en["action.close"]);
  });

  it("returns the key and complains once when nobody has the message", () => {
    const warn = vi.spyOn(console, "warn").mockImplementation(() => undefined);
    const key = `absent.key.${Math.random()}`;
    expect(t(key)).toBe(key);
    expect(t(key)).toBe(key);
    expect(warn).toHaveBeenCalledTimes(1);
    warn.mockRestore();
  });

  it("leaves a placeholder alone when nothing was passed for it", () => {
    register("en", { probe: "before {missing} after" });
    setLang("en");
    expect(t("probe")).toBe("before {missing} after");
  });
});

describe("tags", () => {
  it("names a region, so Intl does not have to guess one", () => {
    expect(tag("en")).toBe("en-GB");
    expect(tag("de")).toBe("de-DE");
    expect(tag("ru")).toBe("ru-RU");
  });

  it("remembers what it was set to", () => {
    setLang("ru");
    expect(lang()).toBe("ru");
  });
});
