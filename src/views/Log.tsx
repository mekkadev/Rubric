/* The reading log, set as a page of the book's own apparatus.
 *
 * Not a dashboard. A sentence of prose says what the figures are, and under it
 * the days are a bar chart made of type: one line per week, Monday to Sunday,
 * each day a rule as long as the minutes read that day, sitting on the baseline
 * grid. The rules are ink, because the minutes are a record; today's rule is
 * vermilion, because today is where the reader is — DESIGN §3 keeps the accent
 * for the reader's own position and marks, and this is one of them.
 *
 * Days with no reading are absent from the engine's list rather than zero, so
 * the weeks are filled in here and a day with nothing draws nothing. */

import { useCallback, useEffect, useMemo, useState } from "react";
import { useShell } from "../App";
import { useLang, useLangSetting, type Words } from "../hooks/useLang";
import { api } from "../lib/ipc";
import { Button } from "../components/ui";
import type { LogSummary } from "../types";
import "../styles/log.css";

const DAY_MS = 86_400_000;

/** At most half a year is drawn. The prose above it counts everything. */
const MAX_WEEKS = 26;

/** The shortest rule that still reads as one, as a share of a day's width. */
const MIN_LENGTH = 10;

/* The engine keeps the log in Unix days — whole days counted in UTC — so every
 * date here is formatted in UTC too. Formatting in the local zone would move a
 * day's reading onto the day before it for anyone west of Greenwich.
 *
 * lib/i18n.ts's `date` and `month` are the helpers for a moment in time; these
 * four are the same idea pinned to UTC and cut short — a weekday's abbreviation,
 * a day without its year — which that file does not offer and which a chart
 * ruled in weeks needs. They are built against the tag the interface is
 * speaking, so they change with the language like everything else. */
interface Dates {
  short: Intl.DateTimeFormat;
  full: Intl.DateTimeFormat;
  dayAndMonth: Intl.DateTimeFormat;
  /** A day, its month and its year. The month standing alone is this with the
   * day struck out; see `withoutDay`. */
  dayMonthAndYear: Intl.DateTimeFormat;
  /** Monday to Sunday, named as the week's own column heads. */
  weekdays: string[];
}

function datesIn(tag: string): Dates {
  const utc = { timeZone: "UTC" } as const;
  const weekdayShort = new Intl.DateTimeFormat(tag, { weekday: "short", ...utc });
  return {
    short: new Intl.DateTimeFormat(tag, { day: "numeric", month: "short", ...utc }),
    full: new Intl.DateTimeFormat(tag, {
      weekday: "long",
      day: "numeric",
      month: "long",
      ...utc,
    }),
    dayAndMonth: new Intl.DateTimeFormat(tag, { day: "numeric", month: "long", ...utc }),
    dayMonthAndYear: new Intl.DateTimeFormat(tag, {
      day: "numeric",
      month: "long",
      year: "numeric",
      ...utc,
    }),
    // Unix day 4 was a Monday, so the week's names start there.
    weekdays: Array.from({ length: 7 }, (_, index) =>
      weekdayShort.format(new Date((4 + index) * DAY_MS)),
    ),
  };
}

const date = (day: number) => new Date(day * DAY_MS);

/** Unix day 0 was a Thursday, which puts Monday three days on. */
const weekdayOf = (day: number) => (((day + 3) % 7) + 7) % 7;

const weekStart = (day: number) => day - weekdayOf(day);

/** Minutes, said the way a person says a length of time out loud. */
const spoken = (w: Words, minutes: number) => w.duration(minutes * 60);

/**
 * A date with its day struck out, so that what is left is the month in the form
 * a date puts it in.
 *
 * This exists for one word in one sentence. The log's opening says "since
 * {when}", and in Russian «с» governs the genitive: «с 12 марта 2026 г.» is
 * what Intl gives for a whole date and is right, but a month asked for on its
 * own comes back nominative — «март 2026 г.» — and «с март 2026 г.» is the kind
 * of mistake that tells a reader the application was written in another
 * language. Asking for the whole date and dropping the day leaves «марта
 * 2026 г.», which is the form the preposition wants. English and German spell
 * the month the same either way, so nothing changes for them.
 *
 * The day's own separator goes with it — the space in "1 August", the ". " in
 * "1. August" — and whatever punctuation is left standing at either end is
 * trimmed. Russian's trailing "г." is not punctuation and stays.
 */
function withoutDay(format: Intl.DateTimeFormat, when: Date): string {
  const parts = format.formatToParts(when);
  const at = parts.findIndex((part) => part.type === "day");
  if (at < 0) return parts.map((part) => part.value).join("");
  const drop = new Set([at]);
  // The literal that belonged to the day: the one after it, or the one before
  // where the day came last.
  if (parts[at + 1]?.type === "literal") drop.add(at + 1);
  else if (parts[at - 1]?.type === "literal") drop.add(at - 1);
  return parts
    .filter((_, index) => !drop.has(index))
    .map((part) => part.value)
    .join("")
    .replace(/\s+/g, " ")
    .replace(/^[\s.,]+/, "")
    .replace(/[\s,]+$/, "");
}

/** How far back the record goes, cut to what still tells the reader something:
 * a month and its year across a year boundary, a day and its month inside the
 * month itself, the month alone in between. */
function since(dates: Dates, earliest: number, today: number): string {
  const first = date(earliest);
  const now = date(today);
  if (first.getUTCFullYear() !== now.getUTCFullYear()) {
    return withoutDay(dates.dayMonthAndYear, first);
  }
  if (first.getUTCMonth() === now.getUTCMonth()) return dates.dayAndMonth.format(first);
  return withoutDay(dates.dayAndMonth, first);
}

interface Week {
  /** The Monday it begins on. */
  start: number;
  days: { day: number; minutes: number }[];
  total: number;
}

interface Chart {
  weeks: Week[];
  /** The longest day drawn, which sets the length of every other rule. */
  longest: number;
  earliest: number;
  todayMinutes: number;
  /** Whether today falls inside the weeks drawn. */
  todayShown: boolean;
  /** Whether reading older than the first week drawn exists. */
  capped: boolean;
}

function chartOf(days: LogSummary["days"], today: number): Chart | null {
  const byDay = new Map<number, number>();
  for (const entry of days) {
    if (entry.minutes <= 0) continue;
    byDay.set(entry.day, (byDay.get(entry.day) ?? 0) + entry.minutes);
  }
  const recorded = [...byDay.keys()].sort((a, b) => a - b);
  const earliest = recorded[0];
  const latest = recorded[recorded.length - 1];
  if (earliest === undefined || latest === undefined) return null;

  // The chart ends with the current week, so the reader's own position is on
  // it. But a log that stopped a year ago would then be followed by fifty
  // blank weeks and no reading at all: when the window that ends today holds
  // nothing, end at the last day that has something instead.
  let end = weekStart(Math.max(latest, today));
  let start = Math.max(weekStart(earliest), end - 7 * (MAX_WEEKS - 1));
  if (start > latest) {
    end = weekStart(latest);
    start = Math.max(weekStart(earliest), end - 7 * (MAX_WEEKS - 1));
  }

  const weeks: Week[] = [];
  let longest = 0;
  for (let monday = start; monday <= end; monday += 7) {
    const week: Week = { start: monday, days: [], total: 0 };
    for (let i = 0; i < 7; i += 1) {
      const day = monday + i;
      const minutes = byDay.get(day) ?? 0;
      week.days.push({ day, minutes });
      week.total += minutes;
      if (minutes > longest) longest = minutes;
    }
    weeks.push(week);
  }

  return {
    weeks,
    longest,
    earliest,
    todayMinutes: byDay.get(today) ?? 0,
    todayShown: today >= start && today <= end + 6,
    capped: weekStart(earliest) < start,
  };
}

/* What the reader has done.
 *
 * Two sentences rather than one built from clauses. English can hang "across
 * four books, and finished one of them" off a comma; German puts the verb where
 * German puts it and Russian declines the noun after the numeral, and neither
 * survives being assembled here. Each shape the sentence takes is a whole key
 * in the catalogue and chooses its own plural. */
function opening(w: Words, dates: Dates, log: LogSummary, earliest: number, today: number): string {
  const said = w.t("log.since", { when: since(dates, earliest, today) });
  const duration = spoken(w, log.total_minutes);
  if (log.books_started === 0) return w.t("log.totalOnly", { duration, since: said });

  const total = w.t("log.total", { duration, since: said, count: log.books_started });
  const rest =
    log.books_finished > 0
      ? w.t("log.finished", { count: log.books_finished })
      : w.t(log.books_started === 1 ? "log.finishedNone.one" : "log.finishedNone.many");
  return `${total} ${rest}`;
}

function cellLabel(w: Words, dates: Dates, day: number, minutes: number, today: number): string {
  const when = day === today ? w.t("log.todayWord") : dates.full.format(date(day));
  return minutes > 0
    ? w.t("log.cell", { when, duration: spoken(w, minutes) })
    : w.t("log.cellNone", { when });
}

export interface LogProps {
  /** The book being read, so the way out leads back to it. */
  bookId?: string | null;
  /** Overrides the default way out, for a host that shows this as a page. */
  onClose?: () => void;
}

export function Log({ bookId = null, onClose }: LogProps) {
  const { go, settings } = useShell();
  /* The interface's language, settled by the page in front. See Index.tsx. */
  useLangSetting(settings.lang);
  const w = useLang();
  const { t } = w;
  const dates = useMemo(() => datesIn(w.tag), [w.tag]);
  const [log, setLog] = useState<LogSummary | null>(null);
  const [failed, setFailed] = useState(false);

  useEffect(() => {
    let live = true;
    void api()
      .then((engine) => engine.readingLog())
      .then((summary) => {
        if (live) setLog(summary);
      })
      .catch(() => {
        if (live) setFailed(true);
      });
    return () => {
      live = false;
    };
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
      const target = event.target;
      if (target instanceof HTMLInputElement || target instanceof HTMLTextAreaElement) return;
      leave();
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [leave]);

  // Fixed when the page opens. Nothing is being logged while it is on screen —
  // reading is counted with a book open — so re-reading the clock would only
  // move the mark under a reader who left the log open across midnight.
  const today = useMemo(() => Math.floor(Date.now() / DAY_MS), []);
  const chart = useMemo(() => (log ? chartOf(log.days, today) : null), [log, today]);

  const asides: string[] = [];
  if (log && chart) {
    if (log.streak > 1) asides.push(t("log.streak", { count: log.streak }));
    if (chart.todayMinutes > 0) {
      asides.push(t("log.today", { duration: spoken(w, chart.todayMinutes) }));
    } else if (chart.todayShown) {
      asides.push(t("log.todayNone"));
    }
  }

  const caption = chart
    ? [
        t("log.caption.weeks"),
        t("log.caption.longest", { duration: spoken(w, chart.longest) }),
        chart.todayMinutes > 0 ? t("log.caption.today") : null,
        chart.capped ? t("log.caption.capped", { count: MAX_WEEKS }) : null,
      ]
        .filter((line): line is string => line !== null)
        .join(" ")
    : "";

  return (
    <main className="log">
      {/* Nothing on this page can be pressed except the way out, so the way
        * out is the one control, and it names where it leads. */}
      <div className="log__head">
        <h1 className="furniture log__title">{t("log.title")}</h1>
        <Button tone="secondary" onClick={leave}>
          {t(bookId ? "action.backToBook" : "action.backToLibrary")}
        </Button>
      </div>

      {failed && <p className="log__prose">{t("log.failed")}</p>}

      {log && !chart && <p className="log__prose">{t("log.none")}</p>}

      {log && chart && (
        <>
          <p className="log__prose">{opening(w, dates, log, chart.earliest, today)}</p>
          {asides.length > 0 && <p className="log__aside">{asides.join(" ")}</p>}

          <table className="log__weeks">
            <caption className="log__caption">{caption}</caption>
            <colgroup>
              <col className="log__column-week" />
              <col span={7} />
              <col className="log__column-total" />
            </colgroup>
            <thead>
              <tr>
                <th scope="col" className="furniture log__corner">
                  {t("log.column.week")}
                </th>
                {dates.weekdays.map((name, index) => (
                  <th key={index} scope="col" className="furniture log__weekday">
                    {name}
                  </th>
                ))}
                <th scope="col" className="furniture log__unit">
                  {t("log.column.minutes")}
                </th>
              </tr>
            </thead>
            <tbody>
              {chart.weeks.map((week) => (
                <tr key={week.start}>
                  <th scope="row" className="log__label">
                    {dates.short.format(date(week.start))}
                  </th>
                  {week.days.map(({ day, minutes }) => (
                    <td
                      key={day}
                      className="log__day"
                      aria-label={cellLabel(w, dates, day, minutes, today)}
                    >
                      {minutes > 0 && (
                        <span
                          className="log__rule"
                          data-today={day === today ? "" : undefined}
                          style={{
                            width: `${Math.max(MIN_LENGTH, (minutes / chart.longest) * 100)}%`,
                          }}
                        />
                      )}
                    </td>
                  ))}
                  <td className="log__total">{week.total > 0 ? w.number(week.total) : ""}</td>
                </tr>
              ))}
            </tbody>
          </table>
        </>
      )}
    </main>
  );
}
