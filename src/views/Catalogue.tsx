/* OPDS feeds. Following a row pushes onto a stack; a book is fetched through
 * the same importer the library index uses. */

import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { useShell } from "../App";
import { useLang, useLangSetting } from "../hooks/useLang";
import { api } from "../lib/ipc";
import { saidFrom, say, type Said } from "../components/Import";
import { Button, Row, Search } from "../components/ui";
import type { Catalogue as Feed, CatalogueEntry } from "../types";
import "../styles/catalogue.css";

const LANDED: Said = { key: "catalogue.landed" };

/** Offered when nothing has been visited yet. The names are the services' own
 * and stand in the catalogue only so the line under each can be translated. */
const KNOWN: readonly { key: string; url: string }[] = [
  { key: "catalogue.known.standardEbooks", url: "https://standardebooks.org/feeds/opds" },
  { key: "catalogue.known.gutenberg", url: "https://m.gutenberg.org/ebooks.opds/" },
];

/** One place on the stack. `query` set means the level is a set of results, and
 * `url` is then the search address the feed advertised rather than the feed. */
interface Level {
  url: string;
  title: string;
  query: string | null;
}

interface Row {
  key: string;
  title: string;
  aside: string;
  /** The aside is not a person's name, so it is set roman rather than italic. */
  plain: boolean;
  mark: string;
  /** The mark is a word for a format, not the section mark. */
  word: boolean;
  /** What the mark means, for a reader who is listening rather than looking. */
  markWords: string;
  summary: string | null;
  state: Said | null;
  run: (() => void) | null;
}

interface Arrival {
  words: Said;
  failed: boolean;
}

function hostOf(address: string): string {
  try {
    return new URL(address).host;
  } catch {
    return address;
  }
}

function fetchingWords(address: string): Said {
  const host = hostOf(address);
  return host === address ? { key: "fetch.working" } : { key: "fetch.fromHost", params: { host } };
}

/* Calibre prints its address as a host and a port, and that is what a reader
 * copies. Assume the unencrypted scheme when none was typed, since a server on
 * the same desk rarely has a certificate. */
function asAddress(typed: string): string {
  return /^[a-z][a-z0-9+.-]*:\/\//i.test(typed) ? typed : `http://${typed}`;
}

const domId = (key: string) => `catalogue-${key}`;

export function Catalogue({ onLeave }: { onLeave?: () => void }) {
  const { go, settings } = useShell();
  useLangSetting(settings.lang);
  const { t } = useLang();
  const [stack, setStack] = useState<Level[]>([]);
  const [feed, setFeed] = useState<Feed | null>(null);
  /** Pages fetched after the first, kept apart so the first is not refetched. */
  const [appended, setAppended] = useState<CatalogueEntry[]>([]);
  const [next, setNext] = useState<string | null>(null);
  const [note, setNote] = useState<Said | null>(null);
  const [moreNote, setMoreNote] = useState<Said | null>(null);
  /** A further page is being fetched, so its button can say so. */
  const [fetchingMore, setFetchingMore] = useState(false);
  const [typed, setTyped] = useState("");
  const [arrivals, setArrivals] = useState<Record<string, Arrival>>({});
  const [selected, setSelected] = useState<string | null>(null);
  const [hovered, setHovered] = useState<string | null>(null);
  /** Books already asked for, so a second click does not fetch a second copy. */
  const asking = useRef<Set<string>>(new Set());

  const here = stack.length > 0 ? stack[stack.length - 1] : undefined;
  const backTo = stack.length > 1 ? stack[stack.length - 2]?.title : undefined;

  const leave = useCallback(() => {
    if (onLeave) onLeave();
    else go({ kind: "index" });
  }, [onLeave, go]);

  const back = useCallback(() => {
    if (stack.length === 0) leave();
    else setStack((held) => held.slice(0, -1));
  }, [stack.length, leave]);

  const push = useCallback((level: Level) => {
    setStack((held) => [...held, level]);
    setSelected(null);
    setTyped("");
  }, []);

  /* A second search from a page of results replaces the first rather than
   * burying it on the stack. */
  const replace = useCallback((level: Level) => {
    setStack((held) => [...held.slice(0, -1), level]);
    setSelected(null);
    setTyped("");
  }, []);

  useEffect(() => {
    setAppended([]);
    setNext(null);
    setMoreNote(null);
    setFetchingMore(false);
    if (!here) {
      setFeed(null);
      setNote(null);
      return;
    }
    let live = true;
    const level = here;
    setFeed(null);
    setNote(fetchingWords(level.url));
    api()
      .then((engine) =>
        level.query === null
          ? engine.catalogue(level.url)
          : engine.catalogueSearch(level.url, level.query),
      )
      .then((fetched) => {
        if (!live) return;
        setFeed(fetched);
        setNext(fetched.next);
        setNote(null);
      })
      .catch((reason: unknown) => {
        if (!live) return;
        setNote(saidFrom(reason));
      });
    return () => {
      live = false;
    };
  }, [here]);

  const fetchMore = useCallback(() => {
    if (!next) return;
    const address = next;
    setNext(null);
    setFetchingMore(true);
    setMoreNote(null);
    api()
      .then((engine) => engine.catalogue(address))
      .then((fetched) => {
        setAppended((held) => [...held, ...fetched.entries]);
        setNext(fetched.next);
        setFetchingMore(false);
      })
      .catch((reason: unknown) => {
        // The page is still there to be asked for again.
        setNext(address);
        setFetchingMore(false);
        setMoreNote(saidFrom(reason));
      });
  }, [next]);

  const fetchBook = useCallback((entry: CatalogueEntry) => {
    const href = entry.href;
    if (asking.current.has(href)) return;
    asking.current.add(href);
    setArrivals((held) => ({ ...held, [href]: { words: fetchingWords(href), failed: false } }));
    api()
      .then((engine) => engine.importUrl(href))
      .then(() => setArrivals((held) => ({ ...held, [href]: { words: LANDED, failed: false } })))
      .catch((reason: unknown) => {
        // Refused, so the reader may ask again once the reason is dealt with.
        asking.current.delete(href);
        setArrivals((held) => ({ ...held, [href]: { words: saidFrom(reason), failed: true } }));
      });
  }, []);

  const rows = useMemo<Row[]>(() => {
    const section = t("mark.section");

    if (!here) {
      const known: Row[] = KNOWN.map((entry) => ({
        key: `known-${entry.url}`,
        title: t(entry.key),
        aside: entry.url,
        plain: true,
        mark: section,
        word: false,
        markWords: t("catalogue.aCatalogue"),
        summary: t(`${entry.key}.note`),
        state: null,
        run: () => push({ url: entry.url, title: t(entry.key), query: null }),
      }));
      return [
        ...known,
        {
          key: "calibre",
          title: t("catalogue.calibre"),
          aside: t("catalogue.calibre.note"),
          plain: true,
          mark: "",
          word: false,
          markWords: "",
          summary: null,
          state: null,
          run: null,
        },
      ];
    }

    const entries = [...(feed?.entries ?? []), ...appended];
    return entries.map((entry, index) => {
      const arrival = arrivals[entry.href];
      const book = entry.kind === "book";
      const mark = book ? t(`format.${entry.format ?? "unknown"}`) : section;
      return {
        key: `entry-${index}-${entry.href}`,
        title: entry.title,
        aside: entry.authors.join(", "),
        plain: false,
        mark,
        word: book,
        markWords: book ? mark : t("catalogue.aCatalogue"),
        summary: entry.summary,
        state: arrival?.words ?? null,
        run: book
          ? () => fetchBook(entry)
          : () => push({ url: entry.href, title: entry.title, query: null }),
      };
    });
  }, [here, feed, appended, arrivals, push, fetchBook, t]);

  const search = feed?.search ?? null;
  const revealed = hovered ?? selected;

  useEffect(() => {
    if (!selected) return;
    document.getElementById(domId(selected))?.scrollIntoView({ block: "nearest" });
  }, [selected]);

  useEffect(() => {
    const onKey = (event: KeyboardEvent) => {
      // A control has already answered this keystroke.
      if (event.defaultPrevented) return;
      const target = event.target;
      if (target instanceof HTMLInputElement || target instanceof HTMLTextAreaElement) return;
      if (event.metaKey || event.ctrlKey || event.altKey) return;
      if (target instanceof HTMLButtonElement && (event.key === "Enter" || event.key === " ")) {
        return;
      }

      if (event.key === "Escape") {
        event.preventDefault();
        back();
        return;
      }
      if (rows.length === 0) return;

      const at = rows.findIndex((row) => row.key === selected);

      if (event.key === "ArrowDown" || event.key === "ArrowUp") {
        event.preventDefault();
        const step = event.key === "ArrowDown" ? 1 : -1;
        const to =
          at < 0
            ? step > 0
              ? 0
              : rows.length - 1
            : Math.min(rows.length - 1, Math.max(0, at + step));
        const row = rows[to];
        if (row) setSelected(row.key);
        return;
      }

      if (event.key === "Enter") {
        const row = at < 0 ? undefined : rows[at];
        if (!row?.run) return;
        event.preventDefault();
        row.run();
      }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [rows, selected, back]);

  const submit = useCallback(() => {
    const asked = typed.trim();
    if (asked.length === 0) return;
    if (here && search) {
      const level = { url: search, title: t("catalogue.searchFor", { query: asked }), query: asked };
      if (here.query === null) push(level);
      else replace(level);
      return;
    }
    if (!here) {
      const address = asAddress(asked);
      push({ url: address, title: hostOf(address), query: null });
    }
  }, [typed, here, search, push, replace, t]);

  const field = !here || search !== null;
  const emptied = here && feed !== null && rows.length === 0;

  const asks = !here
    ? t("catalogue.address")
    : here.query === null
      ? t("catalogue.searchIn", { catalogue: here.title })
      : t("catalogue.searchAgain");
  const hint = t(!here ? "catalogue.hintAddress" : "catalogue.hintWord");
  /* `catalogue.open` follows an address and `action.search` runs a search.
   * English spells the two alike; a language that inflects a verb by its object
   * cannot serve both from one string. */
  const does = t(!here ? "catalogue.open" : "action.search");

  /* One level in, back is the list of catalogues and not the library. */
  const backWords =
    stack.length === 0
      ? t("action.backToLibrary")
      : stack.length === 1 || backTo === undefined
        ? t("catalogue.backToCatalogues")
        : t("catalogue.backTo", { where: backTo });

  return (
    <main className="catalogue">
      <div className="catalogue-head">
        <span className="furniture">{t("catalogue.title")}</span>
        <Button tone="secondary" onClick={back}>
          {backWords}
        </Button>
      </div>

      <h1 className="catalogue-name">{here?.title ?? t("nav.catalogues")}</h1>

      {field && (
        <div className="catalogue-search">
          <Search
            className="catalogue-field"
            aria-label={asks}
            placeholder={!here ? t("catalogue.addressPlaceholder") : asks}
            clearLabel={t("ui.clear")}
            value={typed}
            spellCheck={false}
            autoComplete="off"
            onChange={(event) => setTyped(event.target.value)}
            onSubmit={submit}
            onClear={typed.length > 0 ? () => setTyped("") : undefined}
          />
          <Button tone="primary" onClick={submit} disabled={typed.trim().length === 0}>
            {does}
          </Button>
        </div>
      )}

      <p className="catalogue-note">{note ? say(t, note) : field ? hint : ""}</p>

      {emptied && <p className="catalogue-empty">{t("catalogue.empty")}</p>}

      {/* Deliberately not a listbox: a row here is a real target and the
        * keyboard walks the list from the handler above. */}
      {rows.length > 0 && (
        <ol className="catalogue-list" aria-label={here?.title ?? t("nav.catalogues")}>
          {rows.map((row) => {
            const run = row.run;
            return (
              <li
                key={row.key}
                id={domId(row.key)}
                className="catalogue-row"
                data-inert={run ? undefined : true}
                onMouseEnter={() => setHovered(row.key)}
                onMouseLeave={() => setHovered((held) => (held === row.key ? null : held))}
              >
                <Row
                  title={
                    <span className="catalogue-line">
                      <span className="catalogue-title">{row.title}</span>
                      <span className="catalogue-aside" data-plain={row.plain || undefined}>
                        {row.aside}
                      </span>
                    </span>
                  }
                  note={row.state ? say(t, row.state) : undefined}
                  value={
                    row.mark ? (
                      <span className={row.word ? "catalogue-mark furniture" : "catalogue-mark"}>
                        {row.mark}
                      </span>
                    ) : undefined
                  }
                  selected={selected === row.key}
                  label={[row.title, row.aside, row.markWords].filter(Boolean).join(", ")}
                  onSelect={
                    run
                      ? () => {
                          setSelected(row.key);
                          run();
                        }
                      : undefined
                  }
                />
                {row.summary && revealed === row.key && (
                  <span className="catalogue-summary">{row.summary}</span>
                )}
              </li>
            );
          })}
        </ol>
      )}

      {(next || fetchingMore) && (
        <div className="catalogue-foot">
          <Button
            tone="secondary"
            busy={fetchingMore}
            busyLabel={t("catalogue.fetchingNextPage")}
            onClick={fetchMore}
          >
            {t("catalogue.nextPage")}
          </Button>
        </div>
      )}
      {moreNote && <p className="catalogue-note">{say(t, moreNote)}</p>}
    </main>
  );
}
