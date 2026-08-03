/* A key is written and never read back: `api().setSecret` takes one and
 * `api().hasSecret` answers whether one is set. That is the whole of what this
 * page knows about a key. */

import { useCallback, useEffect, useMemo, useState, type ReactNode } from "react";
import { useShell } from "../App";
import { useLang, useLangSetting, type Words } from "../hooks/useLang";
import { saidFrom, say, type Said } from "../components/Import";
import { Button, Field, Group, Row } from "../components/ui";
import { api } from "../lib/ipc";
import type { AudioExport, BookSummary, NarrationStatus, Voice } from "../types";
import "../styles/studio.css";

/** Characters to a word, as the colophon reckons a book's length. */
const CHARS_PER_WORD = 5.6;

/* Signed 16-bit mono at 24,000 samples a second — the cloud rate, which is the
 * larger of the two the studio renders at, so an estimate of the space audio
 * takes is never short of what it actually took. */
const BYTES_PER_SECOND = 48_000;

const POLL_MS = 2_000;

/** Every cloud voice's id is `cloud:<service>:<voice>`; core/src/narrate/cloud.rs. */
const CLOUD_PREFIX = "cloud:";

/** One service the engine can speak through. The rates are a range because
 * every one of these has more than one tier and none is bound to keep its
 * price; they are used only for the estimate. */
interface Service {
  /** The slug in the voice's id, and in the name its key is kept under. */
  slug: string;
  name: string;
  /** US dollars for a million characters, low and high. */
  low: number;
  high: number;
  /** A key for the extra instruction this service needs pasted, if any. */
  aside: string | null;
  /** The message key for what this service will not accept, or null where
   * nothing about a key can be judged before it is tried. */
  malformed?: (key: string) => string | null;
}

const SERVICES: readonly Service[] = [
  { slug: "openai", name: "OpenAI", low: 12, high: 15, aside: null },
  { slug: "elevenlabs", name: "ElevenLabs", low: 110, high: 300, aside: null },
  {
    slug: "azure",
    name: "Azure",
    low: 16,
    high: 30,
    aside: "studio.service.azure.aside",
    malformed: (key) => (key.includes(":") ? null : "studio.service.azure.malformed"),
  },
  { slug: "google", name: "Google", low: 16, high: 20, aside: null },
];

/** Where a cloud voice's key is kept. The engine reads it under this name. */
const secretName = (slug: string) => `voice.${slug}.key`;

/** The service a voice belongs to, or null for a voice on this machine. A cloud
 * voice from a service with no rate here is still shown and still takes a key;
 * only the cost goes unstated. */
function slugOf(voiceId: string): string | null {
  if (!voiceId.startsWith(CLOUD_PREFIX)) return null;
  const rest = voiceId.slice(CLOUD_PREFIX.length);
  const slug = rest.split(":")[0] ?? "";
  return slug.length > 0 ? slug : null;
}

const serviceOf = (slug: string) => SERVICES.find((service) => service.slug === slug) ?? null;

/** The primary subtag, lowercased, as core/src/narrate/voice.rs::primary has
 * it: `ru-RU`, `ru_RU` and `RU` all give `ru`. */
function primary(tag: string): string {
  return (tag.split(/[-_]/)[0] ?? "").trim().toLowerCase();
}

/** A language's name in the reader's own language, or the tag where there is no
 * name for it. Named by the primary subtag alone — "English", not "British
 * English" — so an `en-GB` voice offered for an `en-US` book does not read as a
 * mismatch it is not. */
function languageName(w: Words, tag: string | null): string {
  const clean = primary(tag ?? "");
  if (!clean) return "";
  try {
    return new Intl.DisplayNames(w.tag, { type: "language" }).of(clean) ?? clean;
  } catch {
    return clean;
  }
}

/** Whether a voice may be offered for a book in `lang`, by the engine's own
 * rule: the primary subtag and nothing else. A book that states no language
 * matches everything. */
function speaks(voice: Voice, lang: string | null): boolean {
  const wanted = primary(lang ?? "");
  if (!wanted) return true;
  return voice.languages.some((held) => primary(held) === wanted);
}

/** The languages a voice holds, written out: "English and Russian".
 * `studio.languages.and` stands in for Intl.ListFormat, which lib/i18n.ts has
 * no helper for. */
function languagesOf(w: Words, voice: Voice): string {
  const names = [...new Set(voice.languages.map((tag) => languageName(w, tag)).filter(Boolean))];
  if (names.length === 0) return w.t("studio.languages.none");
  if (names.length === 1) return names[0] ?? "";
  return w.t("studio.languages.and", {
    list: names.slice(0, -1).join(", "),
    last: names[names.length - 1] ?? "",
  });
}

/** Mirrors core/src/narrate/voice.rs::best_for, which is what the engine uses
 * when the reader has chosen no voice: the exact tag before the same language
 * in another region, then a voice that needs nothing fetched, then the order
 * the engines offered them in. Keep the two in step. */
function bestFor(voices: readonly Voice[], lang: string | null): Voice | null {
  let best: Voice | null = null;
  let bestKey = -1;
  voices.forEach((voice) => {
    if (!speaks(voice, lang)) return;
    const wanted = (lang ?? "").trim().replace(/_/g, "-").toLowerCase();
    const exact = voice.languages.some((held) => held.toLowerCase() === wanted);
    const fit = exact ? 2 : 1;
    const ready = !voice.download ? 2 : voice.download.installed ? 1 : 0;
    const key = fit * 4 + ready;
    if (key > bestKey) {
      best = voice;
      bestKey = key;
    }
  });
  return best;
}

/** What stops a voice being used, in words, or null when nothing does. */
function impediment(w: Words, voice: Voice, lang: string | null): string | null {
  if (!speaks(voice, lang)) {
    return w.t("studio.impediment.language", {
      languages: languagesOf(w, voice),
      language: languageName(w, lang) || w.t("studio.anotherLanguage"),
    });
  }
  if (voice.download && !voice.download.installed) {
    return w.t("studio.impediment.fetch", { size: spellBytes(w, voice.download.bytes) });
  }
  return null;
}

function roundWords(words: number): number {
  if (words >= 10_000) return Math.round(words / 1_000) * 1_000;
  if (words >= 1_000) return Math.round(words / 100) * 100;
  return Math.round(words / 10) * 10;
}

function spellDuration(w: Words, seconds: number): string {
  return seconds < 60 ? w.t("duration.lessThanAMinute") : w.duration(seconds);
}

function spellBytes(w: Words, bytes: number): string {
  if (bytes >= 1_000_000_000) {
    return w.t("unit.gigabytes", { size: (bytes / 1_000_000_000).toFixed(1) });
  }
  if (bytes >= 1_000_000) return w.t("unit.megabytes", { size: Math.round(bytes / 1_000_000) });
  if (bytes >= 1_000) return w.t("unit.kilobytes", { size: Math.round(bytes / 1_000) });
  return w.t("unit.bytes", { count: Math.round(bytes) });
}

/** A sentence the engine wrote, given a full stop. Null and empty stay null, so
 * a caller can fall back to a sentence of its own. */
function stopped(message: string | null): string | null {
  const said = message?.trim() ?? "";
  if (said === "") return null;
  return /[.!?…]$/.test(said) ? said : `${said}.`;
}

/* Every one of these services publishes and bills in US dollars, so the
 * currency is not the reader's to choose. `unit.dollars` carries the sign. */
function money(w: Words, dollars: number): string {
  const amount =
    dollars >= 10
      ? w.number(Math.round(dollars))
      : new Intl.NumberFormat(w.tag, {
          minimumFractionDigits: 2,
          maximumFractionDigits: 2,
        }).format(dollars);
  return w.t("unit.dollars", { amount });
}

/** Lower-case a voice name's leading article so it can sit inside a sentence:
 * "Read by The system voice" is a capital mid-clause. English only — dropping
 * an English article into a German or Russian sentence is worse than the
 * capital it avoided. */
function inSentence(w: Words, name: string): string {
  if (w.lang !== "en") return name;
  return name.startsWith("The ") ? `the ${name.slice(4)}` : name;
}

export interface StudioProps {
  bookId: string;
  /** Where the reader came from: the way out leads back there and is named for
   * it. */
  from?: "reader" | "library";
  /** Overrides the default way out, for a host that shows this as a sheet. */
  onClose?: () => void;
}

export function Studio({ bookId, from = "reader", onClose }: StudioProps) {
  const { go, settings, update } = useShell();
  useLangSetting(settings.lang);
  const w = useLang();
  const { t } = w;

  const [book, setBook] = useState<BookSummary | null>(null);
  const [missing, setMissing] = useState(false);
  const [voices, setVoices] = useState<Voice[]>([]);
  const [keys, setKeys] = useState<Record<string, boolean>>({});
  const [status, setStatus] = useState<NarrationStatus | null>(null);
  /** What is typed in a key field, by service, until it is kept. */
  const [drafts, setDrafts] = useState<Record<string, string>>({});
  /** Why the key last offered to a service was not kept, by service. */
  const [keyTrouble, setKeyTrouble] = useState<Record<string, Said | null>>({});
  const [fetching, setFetching] = useState<string | null>(null);
  const [writing, setWriting] = useState<AudioExport | null>(null);
  const [written, setWritten] = useState<string | null>(null);
  const [trouble, setTrouble] = useState<Said | null>(null);
  /** Bumped to ask the engine for the voices and the keys again. */
  const [reloads, setReloads] = useState(0);

  useEffect(() => {
    let live = true;
    void api()
      .then((engine) => engine.libraryList())
      .then((list) => {
        if (!live) return;
        const found = list.find((entry) => entry.id === bookId) ?? null;
        setBook(found);
        setMissing(found === null);
      })
      .catch(() => {
        if (live) setMissing(true);
      });
    return () => {
      live = false;
    };
  }, [bookId]);

  // Asked for again whenever a voice is fetched or a key is kept: the engine
  // lists a service's voices only once its key is there.
  useEffect(() => {
    let live = true;
    void api()
      .then(async (engine) => {
        const offered = await engine.voices();
        // Every service this page knows of, plus any the engine turns out to be
        // offering that it does not, so a desk never says "no key yet" over a
        // list of voices only a key could have produced.
        const wanted = [
          ...new Set([
            ...SERVICES.map((service) => service.slug),
            ...offered
              .map((voice) => slugOf(voice.id))
              .filter((slug): slug is string => slug !== null),
          ]),
        ];
        const held = await Promise.all(
          wanted.map((slug) =>
            engine
              .hasSecret(secretName(slug))
              .then((yes) => [slug, yes] as const)
              .catch(() => [slug, false] as const),
          ),
        );
        return { offered, held };
      })
      .then(({ offered, held }) => {
        if (!live) return;
        setVoices(offered);
        setKeys(Object.fromEntries(held));
      })
      .catch(() => {
        if (live) setVoices([]);
      });
    return () => {
      live = false;
    };
  }, [reloads]);

  const refresh = useCallback(() => {
    void api()
      .then((engine) => engine.narrationStatus(bookId))
      .then(setStatus)
      .catch(() => undefined);
  }, [bookId]);

  useEffect(() => {
    refresh();
  }, [refresh]);

  const state = status?.state ?? "none";

  useEffect(() => {
    if (state === "ready" || state === "failed") return;
    const timer = window.setInterval(refresh, POLL_MS);
    return () => window.clearInterval(timer);
  }, [state, refresh]);

  const leave = useCallback(() => {
    if (onClose) {
      onClose();
      return;
    }
    go(from === "library" ? { kind: "index" } : { kind: "reader", bookId });
  }, [go, bookId, from, onClose]);

  useEffect(() => {
    const onKey = (event: KeyboardEvent) => {
      if (event.key !== "Escape") return;
      const target = event.target;
      if (target instanceof HTMLInputElement || target instanceof HTMLTextAreaElement) return;
      leave();
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [leave]);

  const lang = book?.language ?? null;

  /* The reader's own choice where they have made one and it is still here,
   * otherwise the one the engine would pick for the book's language. */
  const chosen = useMemo<Voice | null>(() => {
    const kept = settings.voice
      ? (voices.find((voice) => voice.id === settings.voice) ?? null)
      : null;
    return kept ?? bestFor(voices, lang);
  }, [voices, settings.voice, lang]);

  const stopping = chosen ? impediment(w, chosen, lang) : null;
  const usable = chosen !== null && stopping === null;

  const words = book ? roundWords(book.char_count / CHARS_PER_WORD) : 0;
  const audioSeconds = (words / Math.max(1, settings.speechRate)) * 60;

  const choose = useCallback(
    (voice: Voice) => {
      setTrouble(null);
      update({ voice: voice.id });
    },
    [update],
  );

  const fetchVoice = useCallback((voice: Voice) => {
    setTrouble(null);
    setFetching(voice.id);
    void api()
      .then((engine) => engine.installVoice(voice.id))
      .then(() => {
        setFetching(null);
        setReloads((n) => n + 1);
      })
      .catch((reason: unknown) => {
        setFetching(null);
        setTrouble(saidFrom(reason));
      });
  }, []);

  const keep = useCallback(
    (slug: string) => {
      const value = (drafts[slug] ?? "").trim();
      if (!value) return;
      const wrong = serviceOf(slug)?.malformed?.(value) ?? null;
      if (wrong) {
        setKeyTrouble((current) => ({ ...current, [slug]: { key: wrong } }));
        return;
      }
      setKeyTrouble((current) => ({ ...current, [slug]: null }));
      void api()
        .then((engine) => engine.setSecret(secretName(slug), value))
        .then(() => {
          // The key leaves the field the moment it is kept. Nothing on this
          // page ever reads one back.
          setDrafts((current) => ({ ...current, [slug]: "" }));
          setReloads((n) => n + 1);
        })
        .catch((reason: unknown) =>
          setKeyTrouble((current) => ({ ...current, [slug]: saidFrom(reason) })),
        );
    },
    [drafts],
  );

  const begin = useCallback(() => {
    if (!chosen || stopping !== null) return;
    setTrouble(null);
    setWritten(null);
    void api()
      .then((engine) => engine.narrate(bookId, chosen.id))
      .then(refresh)
      .catch((reason: unknown) => setTrouble(saidFrom(reason)));
  }, [bookId, chosen, stopping, refresh]);

  const cancel = useCallback(() => {
    void api()
      .then((engine) => engine.cancelNarration(bookId))
      .then(refresh)
      .catch((reason: unknown) => setTrouble(saidFrom(reason)));
  }, [bookId, refresh]);

  const discard = useCallback(() => {
    setWritten(null);
    void api()
      .then((engine) => engine.clearNarration(bookId))
      .then(refresh)
      .catch((reason: unknown) => setTrouble(saidFrom(reason)));
  }, [bookId, refresh]);

  const write = useCallback(
    (as: AudioExport) => {
      setTrouble(null);
      setWritten(null);
      setWriting(as);
      void api()
        .then((engine) => engine.exportAudiobook(bookId, as))
        .then((where) => {
          setWriting(null);
          setWritten(where);
        })
        .catch((reason: unknown) => {
          setWriting(null);
          setTrouble(saidFrom(reason));
        });
    },
    [bookId],
  );

  const here = voices.filter(
    (voice) => voice.kind !== "cloud" && (!voice.download || voice.download.installed),
  );
  const toFetch = voices.filter(
    (voice) => voice.kind !== "cloud" && voice.download !== null && !voice.download.installed,
  );
  /** The slugs a service is known for, plus any cloud slug the engine offered
   * that this page has no rate for. */
  const slugs = [
    ...SERVICES.map((service) => service.slug),
    ...voices
      .map((voice) => slugOf(voice.id))
      .filter((slug): slug is string => slug !== null && !SERVICES.some((s) => s.slug === slug)),
  ];
  const desks = [...new Set(slugs)];

  /* Whether there is audio to throw away, which gates the discard button: it
   * must not appear under the sentence "Nothing rendered yet." */
  const rendered = status
    ? status.state !== "none" && (status.seconds > 0 || status.done > 0)
    : false;
  const cloudService = chosen ? serviceOf(slugOf(chosen.id) ?? "") : null;

  /* Each shape of the opening is a whole sentence in the catalogue rather than
   * clauses joined here: no two of these languages join clauses the same way. */
  const opening = (() => {
    if (!book) return "";
    const length = t("studio.length", {
      title: book.title,
      words: w.approximate(words),
      count: book.chapter_count,
    });
    if (!chosen) {
      return `${length} ${t("studio.noVoiceFor", {
        language: languageName(w, lang) || t("studio.thisBooksLanguage"),
      })}`;
    }
    const pace = { rate: settings.speechRate, duration: spellDuration(w, audioSeconds) };
    if (stopping) {
      return `${length} ${t("studio.estimate", pace)} ${t("studio.voiceStopped", {
        voice: chosen.name,
        reason: stopping,
      })}`;
    }
    return `${length} ${t("studio.readBy", { ...pace, voice: inSentence(w, chosen.name) })}`;
  })();

  const cost = (() => {
    if (!book || !chosen || chosen.kind !== "cloud") return null;
    const characters = book.char_count;
    const million = characters / 1_000_000;
    if (!cloudService) {
      return t("studio.cost.unknownRate", { characters, voice: chosen.name });
    }
    const stated = t("studio.cost", {
      low: money(w, million * cloudService.low),
      high: money(w, million * cloudService.high),
      characters,
      service: cloudService.name,
      rateLow: money(w, cloudService.low),
      rateHigh: money(w, cloudService.high),
    });
    return rendered ? `${stated} ${t("studio.cost.carried")}` : stated;
  })();

  const progress = (() => {
    if (!status) return "";
    const total = status.total;
    const duration = spellDuration(w, status.seconds);
    switch (status.state) {
      case "rendering":
        return t("studio.progress.rendering", {
          chapter: Math.min(status.done + 1, total || 1),
          total,
          duration,
        });
      case "queued":
        return t("studio.progress.queued", { chapter: status.done, total, duration });
      case "ready":
        return t("studio.progress.ready", { count: total, duration });
      case "failed":
        // The engine writes its refusals as clauses to be set in a sentence.
        // Here one stands on its own, so it is given a full stop.
        return stopped(status.message) ?? t("studio.progress.failed");
      case "none":
      default:
        return t("studio.progress.none");
    }
  })();

  const voiceRow = (voice: Voice, note: string | null, trailing?: ReactNode) => {
    const blocked = !speaks(voice, lang);
    const reason = blocked ? impediment(w, voice, lang) : null;
    const waiting = voice.download && !voice.download.installed;
    return (
      <Row
        key={voice.id}
        title={voice.name}
        note={reason ?? note ?? voice.note}
        value={waiting && voice.download ? spellBytes(w, voice.download.bytes) : undefined}
        trailing={trailing}
        selected={chosen?.id === voice.id}
        disabled={blocked}
        onSelect={() => choose(voice)}
      />
    );
  };

  return (
    <main className="studio">
      <div className="studio__head">
        <h1 className="furniture studio__title">{t("studio.title")}</h1>
        <Button tone="quiet" onClick={leave}>
          {t(from === "library" ? "action.backToLibrary" : "action.backToBook")}
        </Button>
      </div>

      {missing && <p className="studio__prose">{t("studio.missing")}</p>}

      {book && (
        <>
          <p className="studio__prose">{opening}</p>
          {cost && <p className="studio__aside studio__aside--block">{cost}</p>}

          <Group title={t("studio.group.here")}>
            {here.length === 0 ? (
              <p className="studio__reason">{t("studio.here.none")}</p>
            ) : (
              here.map((voice) => voiceRow(voice, null))
            )}
          </Group>

          <Group title={t("studio.group.toFetch")}>
            {toFetch.length === 0 ? (
              <p className="studio__reason">{t("studio.toFetch.none")}</p>
            ) : (
              toFetch.map((voice) =>
                voiceRow(
                  voice,
                  voice.note,
                  <Button
                    tone="quiet"
                    busy={fetching === voice.id}
                    busyLabel={t("studio.fetching")}
                    onClick={() => fetchVoice(voice)}
                  >
                    {t("studio.fetch")}
                  </Button>,
                ),
              )
            )}
          </Group>

          <h2 className="furniture studio__section">{t("studio.group.keys")}</h2>
          {desks.map((slug) => {
            const service = serviceOf(slug);
            const name = service?.name ?? slug;
            const held = keys[slug] === true;
            const offered = voices.filter((voice) => slugOf(voice.id) === slug);
            const draft = drafts[slug] ?? "";
            return (
              <Group
                key={slug}
                title={name}
                note={t(held ? "studio.key.held" : "studio.key.none")}
              >
                <div className="studio__keying">
                  <Field
                    type="password"
                    className="studio__key"
                    value={draft}
                    placeholder={t(held ? "studio.key.replace" : "studio.key.paste")}
                    aria-label={t("studio.key.field", { service: name })}
                    autoComplete="off"
                    spellCheck={false}
                    hint={t(service?.aside ?? "studio.key.hint")}
                    error={keyTrouble[slug] ? say(t, keyTrouble[slug]) : undefined}
                    onChange={(event) =>
                      setDrafts((current) => ({ ...current, [slug]: event.target.value }))
                    }
                    onKeyDown={(event) => {
                      if (event.key !== "Enter") return;
                      event.preventDefault();
                      keep(slug);
                    }}
                  />
                  <Button
                    tone="secondary"
                    disabled={draft.trim().length === 0}
                    onClick={() => keep(slug)}
                  >
                    {t("studio.key.keep")}
                  </Button>
                </div>
                {offered.length === 0 ? (
                  <p className="studio__reason">
                    {t(held ? "studio.service.noVoices" : "studio.service.appearWithKey", {
                      service: name,
                    })}
                  </p>
                ) : (
                  offered.map((voice) =>
                    voiceRow(voice, t("studio.service.billed", { service: name })),
                  )
                )}
              </Group>
            );
          })}

          <h2 className="furniture studio__section">{t("studio.group.rendering")}</h2>
          <p className="studio__prose" aria-live="polite">
            {progress}
          </p>

          {state === "ready" && status?.voice && (
            <p className="studio__aside studio__aside--block">
              {t("studio.renderedBy", {
                voice: voices.find((voice) => voice.id === status.voice)?.name ?? status.voice,
              })}
            </p>
          )}

          <div className="studio__actions">
            {(state === "none" || state === "failed") && (
              <Button tone="primary" onClick={begin} disabled={!usable}>
                {t(state === "failed" ? "action.tryAgain" : "studio.begin")}
              </Button>
            )}
            {state === "queued" && (
              <Button tone="primary" onClick={begin} disabled={!usable}>
                {t("studio.carryOn")}
              </Button>
            )}
            {state === "rendering" && (
              <Button tone="secondary" onClick={cancel}>
                {t("studio.stopRendering")}
              </Button>
            )}
            {rendered && state !== "rendering" && (
              <Button tone="quiet" onClick={discard}>
                {t("studio.discard")}
              </Button>
            )}
          </div>

          {!usable && (state === "none" || state === "queued" || state === "failed") && (
            <p className="studio__reason">
              {t(chosen ? "studio.chooseUsableVoice" : "studio.noVoiceToRender")}
            </p>
          )}

          {rendered && state !== "rendering" && status && (
            <p className="studio__aside studio__aside--block">
              {t("studio.discard.frees", {
                size: spellBytes(w, status.seconds * BYTES_PER_SECOND),
              })}
            </p>
          )}

          {state === "ready" && (
            <Group title={t("studio.group.waysOut")}>
              <Row
                title={t("studio.m4b")}
                note={t("studio.m4b.note")}
                trailing={
                  <Button
                    tone="secondary"
                    busy={writing === "m4b"}
                    busyLabel={t("studio.writing")}
                    onClick={() => write("m4b")}
                  >
                    {t("studio.write")}
                  </Button>
                }
              />
              <Row
                title={t("studio.folder")}
                note={t("studio.folder.note")}
                trailing={
                  <Button
                    tone="secondary"
                    busy={writing === "chapters"}
                    busyLabel={t("studio.writing")}
                    onClick={() => write("chapters")}
                  >
                    {t("studio.write")}
                  </Button>
                }
              />
            </Group>
          )}

          {written && (
            <p className="studio__aside studio__aside--block">
              {t("studio.written", { where: written })}
            </p>
          )}
          {trouble && <p className="studio__reason">{say(t, trouble)}</p>}
        </>
      )}
    </main>
  );
}
