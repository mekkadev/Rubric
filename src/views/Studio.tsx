/* The studio: where a reader turns a book into an audiobook.
 *
 * Set as a page of the book's apparatus and not as a wizard. There are no
 * steps, nothing is disclosed one panel at a time, and nothing is hidden until
 * a previous decision has been made: the whole of it — what the book is, which
 * voices this machine can offer, what a cloud voice would cost, what has been
 * rendered so far and the two ways out — stands on one page in the order a
 * reader would ask about it. A page can be read in any direction. A wizard
 * cannot, and a reader who wants to know the cost before choosing a voice
 * should not have to choose one to find out.
 *
 * Five things here are deliberate.
 *
 * **The actions are objects, not words.** For three versions "fetch", "keep"
 * and "begin" were words in ink at the end of a line, indistinguishable from
 * the prose they sat in, and a reader could not tell what was pressable.
 * DESIGN §6b settled it: they are Buttons now, from components/ui.tsx, and
 * begin is the primary one because rendering a book is what this page exists
 * for. The words did not change. The boundary is what was missing.
 *
 * **No voice is silently withheld.** A voice that cannot read this book's
 * language is listed, disabled, with the reason on its own second line — an
 * absent voice reads as a broken application, and a reader hunting for the
 * voice they installed yesterday will conclude the feature is broken rather
 * than that their book is in Russian.
 *
 * **A key is written and never read back.** `api().setSecret` takes it and
 * `api().hasSecret` answers whether one is set; that is the whole of what this
 * page knows. The field is emptied the moment the key is kept, so the key is
 * not left sitting in a form for the next person at the machine.
 *
 * **Cost is stated before the work, as a range, and called an estimate.** It is
 * characters times the service's published rate. Rates change and none of them
 * is ours, so it is given as a range and as "about", and the sentence says
 * plainly whose bill it is.
 *
 * **Progress is a line of type.** Which chapter of how many, and the audio so
 * far. Not a bar: a bar of a book being read aloud is a lie about linearity —
 * chapters differ in length by a factor of ten — and DESIGN §7 has no animation
 * for "work is happening" because a sentence that changes is the honest form of
 * it.
 */

import { useCallback, useEffect, useMemo, useState, type ReactNode } from "react";
import { useShell } from "../App";
import { Button, Field, Group, Row } from "../components/ui";
import { api } from "../lib/ipc";
import type { AudioExport, BookSummary, NarrationStatus, Voice } from "../types";
import "../styles/studio.css";

/** Characters to a word, as the colophon reckons a book's length. */
const CHARS_PER_WORD = 5.6;

/* Signed 16-bit mono, which is the one format the studio keeps. A neural voice
 * renders at 22,050 samples a second and a cloud voice at 24,000, so this is
 * the larger of the two: a figure for the space audio takes should never be
 * short of what it actually took. */
const BYTES_PER_SECOND = 48_000;

/** How often the rendering is asked where it has got to. */
const POLL_MS = 2_000;

/** Every cloud voice's id is `cloud:<service>:<voice>`; core/src/narrate/cloud.rs. */
const CLOUD_PREFIX = "cloud:";

const decimal = new Intl.NumberFormat();

/* ---- The services that bill ---------------------------------------------- */

/** One service the engine can speak through, with what it charges.
 *
 * The rates are dollars for a million characters, as each service publishes
 * them, and they are held as a range because every one of these has more than
 * one tier and none of them is bound to keep the price. They are used for one
 * purpose only: telling a reader roughly what an eight-hour book will cost
 * before they start it rather than after. */
interface Service {
  /** The slug in the voice's id, and in the name its key is kept under. */
  slug: string;
  name: string;
  /** US dollars for a million characters, low and high. */
  low: number;
  high: number;
  /** Anything else the reader has to paste, in words. */
  aside: string | null;
  /** A key this service will not accept, in words, or null where nothing about
   * a key can be judged before it is tried. */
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
    aside:
      "Azure wants a region as well as a key. Write it in front of the key with a colon between, as the portal page prints it.",
    malformed: (key) =>
      key.includes(":")
        ? null
        : "This is a key on its own. Azure wants the region in front of it, with a colon between.",
  },
  { slug: "google", name: "Google", low: 16, high: 20, aside: null },
];

/** Where a cloud voice's key is kept. The engine reads it under this name. */
const secretName = (slug: string) => `voice.${slug}.key`;

/** The service a voice belongs to, or null for a voice that belongs to this
 * machine. A cloud voice from a service this page has no rate for is still
 * shown, and still takes a key; it is only the cost that goes unstated. */
function slugOf(voiceId: string): string | null {
  if (!voiceId.startsWith(CLOUD_PREFIX)) return null;
  const rest = voiceId.slice(CLOUD_PREFIX.length);
  const slug = rest.split(":")[0] ?? "";
  return slug.length > 0 ? slug : null;
}

const serviceOf = (slug: string) => SERVICES.find((service) => service.slug === slug) ?? null;

/* ---- Languages ----------------------------------------------------------- */

const LANGUAGE_NAMES = (() => {
  try {
    return new Intl.DisplayNames(undefined, { type: "language" });
  } catch {
    return null;
  }
})();

/** The primary subtag, lowercased, as core/src/narrate/voice.rs::primary has
 * it: `ru-RU`, `ru_RU` and `RU` all give `ru`. */
function primary(tag: string): string {
  return (tag.split(/[-_]/)[0] ?? "").trim().toLowerCase();
}

/** A language's name in the reader's own language, or the tag when the machine
 * has no name for it.
 *
 * Named by the primary subtag alone, because that is the whole of what decides
 * whether a voice may read a book: "English", not "British English", so that a
 * `en-GB` voice offered for an `en-US` book does not read as a mismatch it is
 * not. */
function languageName(tag: string | null): string {
  const clean = primary(tag ?? "");
  if (!clean) return "";
  try {
    return LANGUAGE_NAMES?.of(clean) ?? clean;
  } catch {
    return clean;
  }
}

/** Whether a voice should be offered for a book in `lang`, by the engine's own
 * rule: the primary subtag and nothing else, so an `en-GB` voice reads an
 * `en-US` book and a `ru-RU` voice does not go near it. A book that states no
 * language matches everything — there is nothing to judge a voice against, and
 * hiding every voice would leave the page empty for no stated reason. */
function speaks(voice: Voice, lang: string | null): boolean {
  const wanted = primary(lang ?? "");
  if (!wanted) return true;
  return voice.languages.some((held) => primary(held) === wanted);
}

/** The languages a voice holds, written out: "English and Russian". */
function languagesOf(voice: Voice): string {
  const names = [...new Set(voice.languages.map((tag) => languageName(tag)).filter(Boolean))];
  if (names.length === 0) return "no language it states";
  if (names.length === 1) return names[0] ?? "";
  return `${names.slice(0, -1).join(", ")} and ${names[names.length - 1] ?? ""}`;
}

/* ---- Choosing a voice ---------------------------------------------------- */

/** Mirrors core/src/narrate/voice.rs::best_for, which is what the engine will
 * actually use when the reader has chosen no voice: the exact tag before the
 * same language in another region, then a voice that needs nothing fetched,
 * then the order the engines offered them in. */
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
function impediment(voice: Voice, lang: string | null): string | null {
  if (!speaks(voice, lang)) {
    const book = languageName(lang);
    return `Reads ${languagesOf(voice)}. This book is in ${book || "another language"}.`;
  }
  if (voice.download && !voice.download.installed) {
    return `${spellBytes(voice.download.bytes)} to fetch before it can read.`;
  }
  return null;
}

/* ---- Figures, in words --------------------------------------------------- */

/** Rounded to a figure the reader can trust, not to the character. */
function roundWords(words: number): number {
  if (words >= 10_000) return Math.round(words / 1_000) * 1_000;
  if (words >= 1_000) return Math.round(words / 100) * 100;
  return Math.round(words / 10) * 10;
}

function plainMinutes(minutes: number): string {
  return minutes === 1 ? "a minute" : `${minutes} minutes`;
}

function spellDuration(seconds: number): string {
  const minutes = Math.round(seconds / 60);
  if (minutes < 1) return "less than a minute";
  if (minutes < 60) return plainMinutes(minutes);
  const hours = Math.floor(minutes / 60);
  const rest = minutes % 60;
  const spelled = hours === 1 ? "an hour" : `${hours} hours`;
  return rest === 0 ? spelled : `${spelled} and ${plainMinutes(rest)}`;
}

function spellBytes(bytes: number): string {
  if (bytes >= 1_000_000_000) return `${(bytes / 1_000_000_000).toFixed(1)} GB`;
  if (bytes >= 1_000_000) return `${Math.round(bytes / 1_000_000)} MB`;
  if (bytes >= 1_000) return `${Math.round(bytes / 1_000)} kB`;
  return `${Math.round(bytes)} bytes`;
}

/** A sentence the engine wrote, closed. Null and empty stay null, so a caller
 * can fall back to a sentence of its own. */
function stopped(message: string | null): string | null {
  const said = message?.trim() ?? "";
  if (said === "") return null;
  return /[.!?…]$/.test(said) ? said : `${said}.`;
}

/** Dollars, to the cent where a cent still means something. */
function money(dollars: number): string {
  return dollars >= 10 ? `$${Math.round(dollars)}` : `$${dollars.toFixed(2)}`;
}

/** A voice's name set inside a sentence rather than at the head of one. The
 * system's voice is called "The system voice", and "Read by The system voice"
 * is a capital in the middle of a clause. Only a leading article is touched. */
function inSentence(name: string): string {
  return name.startsWith("The ") ? `the ${name.slice(4)}` : name;
}

/** What the engine said, shown to the reader unchanged. */
function sentenceFrom(reason: unknown): string {
  if (typeof reason === "string") return reason;
  if (reason instanceof Error) return reason.message;
  if (reason && typeof reason === "object" && "message" in reason) {
    const message = (reason as { message: unknown }).message;
    if (typeof message === "string") return message;
  }
  return "that did not work";
}

/* ---- The page ------------------------------------------------------------ */

export interface StudioProps {
  /** The book being made into an audiobook. */
  bookId: string;
  /** Where the reader came from, which is where the way out leads and what it
   * is called. The word at the foot of the reading page sends "reader"; a
   * book's row in the library sends "library". */
  from?: "reader" | "library";
  /** Overrides the default way out, for a host that shows this as a sheet. */
  onClose?: () => void;
}

export function Studio({ bookId, from = "reader", onClose }: StudioProps) {
  const { go, settings, update } = useShell();

  const [book, setBook] = useState<BookSummary | null>(null);
  const [missing, setMissing] = useState(false);
  const [voices, setVoices] = useState<Voice[]>([]);
  const [keys, setKeys] = useState<Record<string, boolean>>({});
  const [status, setStatus] = useState<NarrationStatus | null>(null);
  /** What is typed in a key field, by service, until it is kept. */
  const [drafts, setDrafts] = useState<Record<string, string>>({});
  /** Why the key last offered to a service was not kept, by service. It is set
   * under the field it belongs to, not at the foot of the page. */
  const [keyTrouble, setKeyTrouble] = useState<Record<string, string>>({});
  /** The voice being fetched, so its button can say so while it happens. */
  const [fetching, setFetching] = useState<string | null>(null);
  /** The audiobook being written out, for the same reason. */
  const [writing, setWriting] = useState<AudioExport | null>(null);
  /** Where an audiobook was last written. */
  const [written, setWritten] = useState<string | null>(null);
  /** A sentence about the last thing asked for that did not work. */
  const [trouble, setTrouble] = useState<string | null>(null);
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

  // The voices, and whether each service has a key. Asked for again whenever a
  // voice is fetched or a key is kept, because both change what is on offer:
  // the engine lists a service's voices only once its key is there.
  useEffect(() => {
    let live = true;
    void api()
      .then(async (engine) => {
        const offered = await engine.voices();
        // Every service this page knows of, and any the engine turns out to be
        // offering that it does not, so a desk never says "no key yet" over a
        // list of voices that only a key could have produced.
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

  /* The rendering is asked where it has got to while there is anywhere for it
   * to get to. A finished book and a failed one are asked once and then left
   * alone; asking again is what the buttons below do. */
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

  /* The voice this book would be read in: the reader's own choice where they
   * have made one and it is here, and otherwise the one the engine would pick
   * for the book's language. */
  const chosen = useMemo<Voice | null>(() => {
    const kept = settings.voice
      ? (voices.find((voice) => voice.id === settings.voice) ?? null)
      : null;
    return kept ?? bestFor(voices, lang);
  }, [voices, settings.voice, lang]);

  const stopping = chosen ? impediment(chosen, lang) : null;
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
        setTrouble(sentenceFrom(reason));
      });
  }, []);

  const keep = useCallback(
    (slug: string) => {
      const value = (drafts[slug] ?? "").trim();
      if (!value) return;
      const wrong = serviceOf(slug)?.malformed?.(value) ?? null;
      if (wrong) {
        setKeyTrouble((current) => ({ ...current, [slug]: wrong }));
        return;
      }
      setKeyTrouble((current) => ({ ...current, [slug]: "" }));
      void api()
        .then((engine) => engine.setSecret(secretName(slug), value))
        .then(() => {
          // The key leaves the field the moment it is kept. Nothing on this
          // page ever reads one back.
          setDrafts((current) => ({ ...current, [slug]: "" }));
          setReloads((n) => n + 1);
        })
        .catch((reason: unknown) =>
          setKeyTrouble((current) => ({ ...current, [slug]: sentenceFrom(reason) })),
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
      .catch((reason: unknown) => setTrouble(sentenceFrom(reason)));
  }, [bookId, chosen, stopping, refresh]);

  const cancel = useCallback(() => {
    void api()
      .then((engine) => engine.cancelNarration(bookId))
      .then(refresh)
      .catch((reason: unknown) => setTrouble(sentenceFrom(reason)));
  }, [bookId, refresh]);

  const discard = useCallback(() => {
    setWritten(null);
    void api()
      .then((engine) => engine.clearNarration(bookId))
      .then(refresh)
      .catch((reason: unknown) => setTrouble(sentenceFrom(reason)));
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
          setTrouble(sentenceFrom(reason));
        });
    },
    [bookId],
  );

  /* ---- What each group holds --------------------------------------------- */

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

  /* Whether there is audio to throw away. A book with no narration has none
   * whatever else the page says: offering to discard it under the sentence
   * "Nothing rendered yet." is the page contradicting itself. */
  const rendered = status
    ? status.state !== "none" && (status.seconds > 0 || status.done > 0)
    : false;
  const cloudService = chosen ? serviceOf(slugOf(chosen.id) ?? "") : null;

  const opening = (() => {
    if (!book) return "";
    const length = `${book.title} runs to ${decimal.format(words)} words in ${book.chapter_count} ${
      book.chapter_count === 1 ? "chapter" : "chapters"
    }.`;
    if (!chosen) {
      const named = languageName(lang);
      return `${length} No voice on this machine reads ${named || "this book's language"} yet. Every voice the engine knows is below, with what each of them would need.`;
    }
    const pace = `At ${settings.speechRate} words a minute — the pace speech is set to — that comes to about ${spellDuration(audioSeconds)} of audio`;
    if (stopping) {
      return `${length} ${pace}. ${chosen.name} is the voice in hand and cannot read it yet. ${stopping}`;
    }
    return `${length} Read by ${inSentence(chosen.name)}, ${pace.charAt(0).toLowerCase()}${pace.slice(1)}.`;
  })();

  const cost = (() => {
    if (!book || !chosen || chosen.kind !== "cloud") return null;
    const characters = book.char_count;
    const million = characters / 1_000_000;
    if (!cloudService) {
      return `${decimal.format(characters)} characters would be sent to the service behind ${chosen.name} and billed to your key. This page does not know that service's rate, so it will not guess at the figure.`;
    }
    const low = money(million * cloudService.low);
    const high = money(million * cloudService.high);
    const carried = rendered ? " Chapters already rendered are not asked for again, so carrying on costs less than this." : "";
    return `About ${low} to ${high}: ${decimal.format(characters)} characters at ${cloudService.name}'s published rate of $${cloudService.low} to $${cloudService.high} for a million, in US dollars. It is an estimate — the rate is theirs and it changes, and the bill is theirs too.${carried}`;
  })();

  const progress = (() => {
    if (!status) return "";
    const total = status.total;
    switch (status.state) {
      case "rendering":
        return `Chapter ${Math.min(status.done + 1, total || 1)} of ${total}. ${spellDuration(
          status.seconds,
        )} of audio so far.`;
      case "queued":
        return `Stopped after chapter ${status.done} of ${total}, with ${spellDuration(
          status.seconds,
        )} of audio kept. Carrying on begins where it left off.`;
      case "ready":
        return `Rendered whole: ${total} ${total === 1 ? "chapter" : "chapters"}, ${spellDuration(
          status.seconds,
        )} of audio.`;
      case "failed":
        // The engine writes its refusals as sentences for a reader, but it
        // writes them as clauses to be put in a sentence. Here one stands on
        // its own between two full stops, so it is given one.
        return stopped(status.message) ?? "The rendering stopped before the end of the book.";
      case "none":
      default:
        return "Nothing rendered yet.";
    }
  })();

  /* A voice, as a line of a list that leads to its own choosing. The row is the
   * target across its whole width; the button at its end, where there is one,
   * is its own. A voice that cannot read this book is disabled with its reason
   * on the second line — not in a parenthesis after its name, which is where a
   * reason goes to be missed. */
  const voiceRow = (voice: Voice, note: string | null, trailing?: ReactNode) => {
    const blocked = !speaks(voice, lang);
    const reason = blocked ? impediment(voice, lang) : null;
    const waiting = voice.download && !voice.download.installed;
    return (
      <Row
        key={voice.id}
        title={voice.name}
        note={reason ?? note ?? voice.note}
        value={waiting && voice.download ? spellBytes(voice.download.bytes) : undefined}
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
        <h1 className="furniture studio__title">studio</h1>
        <Button tone="quiet" onClick={leave}>
          {from === "library" ? "Back to the library" : "Back to the book"}
        </Button>
      </div>

      {missing && <p className="studio__prose">That book is not in the library.</p>}

      {book && (
        <>
          <p className="studio__prose">{opening}</p>
          {cost && <p className="studio__aside studio__aside--block">{cost}</p>}

          <Group title="on this Mac">
            {here.length === 0 ? (
              <p className="studio__reason">This machine offers no voice of its own.</p>
            ) : (
              here.map((voice) => voiceRow(voice, null))
            )}
          </Group>

          <Group title="to fetch first">
            {toFetch.length === 0 ? (
              <p className="studio__reason">Nothing waiting to be fetched.</p>
            ) : (
              toFetch.map((voice) =>
                voiceRow(
                  voice,
                  voice.note,
                  <Button
                    tone="quiet"
                    busy={fetching === voice.id}
                    busyLabel="Fetching"
                    onClick={() => fetchVoice(voice)}
                  >
                    Fetch
                  </Button>,
                ),
              )
            )}
          </Group>

          <h2 className="furniture studio__section">with a key of your own</h2>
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
                note={held ? "A key is kept for this service." : "No key yet."}
              >
                <div className="studio__keying">
                  <Field
                    type="password"
                    className="studio__key"
                    value={draft}
                    placeholder={held ? "paste another key to replace it" : "paste the key"}
                    aria-label={`${name} key`}
                    autoComplete="off"
                    spellCheck={false}
                    hint={
                      service?.aside ??
                      "Kept with the library, and sent nowhere but the service it belongs to."
                    }
                    error={keyTrouble[slug] || undefined}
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
                    Keep the key
                  </Button>
                </div>
                {offered.length === 0 ? (
                  <p className="studio__reason">
                    {held
                      ? `No voice came back from ${name}. The key may be for another product, or the service may be unreachable.`
                      : `Voices from ${name} appear here once a key is kept. Nothing is sent anywhere until one is.`}
                  </p>
                ) : (
                  offered.map((voice) => voiceRow(voice, `${name}, billed to your key`))
                )}
              </Group>
            );
          })}

          <h2 className="furniture studio__section">the rendering</h2>
          <p className="studio__prose" aria-live="polite">
            {progress}
          </p>

          {state === "ready" && status?.voice && (
            <p className="studio__aside studio__aside--block">
              Read by {voices.find((voice) => voice.id === status.voice)?.name ?? status.voice}.
            </p>
          )}

          <div className="studio__actions">
            {(state === "none" || state === "failed") && (
              <Button tone="primary" onClick={begin} disabled={!usable}>
                {state === "failed" ? "Try again" : "Begin the rendering"}
              </Button>
            )}
            {state === "queued" && (
              <Button tone="primary" onClick={begin} disabled={!usable}>
                Carry on
              </Button>
            )}
            {state === "rendering" && (
              <Button tone="secondary" onClick={cancel}>
                Stop the rendering
              </Button>
            )}
            {rendered && state !== "rendering" && (
              <Button tone="quiet" onClick={discard}>
                Throw the audio away
              </Button>
            )}
          </div>

          {!usable && (state === "none" || state === "queued" || state === "failed") && (
            <p className="studio__reason">
              {chosen
                ? "Choose a voice that can read this book, or settle what the one above needs, and the rendering can begin."
                : "There is no voice to render with yet."}
            </p>
          )}

          {rendered && state !== "rendering" && status && (
            <p className="studio__aside studio__aside--block">
              Throwing it away frees about {spellBytes(status.seconds * BYTES_PER_SECOND)} and leaves
              the book itself untouched.
            </p>
          )}

          {state === "ready" && (
            /* What each one is, set under its own name rather than opposite it.
             * A value at the right of a row is two or three words; these are
             * sentences, and a sentence set right-aligned rags down its left
             * edge the moment it wraps. */
            <Group title="two ways out">
              <Row
                title="An M4B"
                note="one file with chapter marks and the cover in it, for other players"
                trailing={
                  <Button
                    tone="secondary"
                    busy={writing === "m4b"}
                    busyLabel="Writing"
                    onClick={() => write("m4b")}
                  >
                    Write it
                  </Button>
                }
              />
              <Row
                title="A folder of chapters"
                note="one file a chapter, uncompressed, with the cover and a playlist beside them"
                trailing={
                  <Button
                    tone="secondary"
                    busy={writing === "chapters"}
                    busyLabel="Writing"
                    onClick={() => write("chapters")}
                  >
                    Write it
                  </Button>
                }
              />
            </Group>
          )}

          {written && <p className="studio__aside studio__aside--block">Written to {written}.</p>}
          {trouble && <p className="studio__reason">{trouble}</p>}
        </>
      )}
    </main>
  );
}
