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
 * day's reading onto the day before it for anyone west of Greenwich. */
const dateShort = new Intl.DateTimeFormat(undefined, {
  day: "numeric",
  month: "short",
  timeZone: "UTC",
});
const dateFull = new Intl.DateTimeFormat(undefined, {
  weekday: "long",
  day: "numeric",
  month: "long",
  timeZone: "UTC",
});
const dayAndMonth = new Intl.DateTimeFormat(undefined, {
  day: "numeric",
  month: "long",
  timeZone: "UTC",
});
const monthOnly = new Intl.DateTimeFormat(undefined, { month: "long", timeZone: "UTC" });
const monthAndYear = new Intl.DateTimeFormat(undefined, {
  month: "long",
  year: "numeric",
  timeZone: "UTC",
});
const weekdayShort = new Intl.DateTimeFormat(undefined, { weekday: "short", timeZone: "UTC" });

/** Unix day 4 was a Monday, so the week's names start there. */
const WEEKDAYS = Array.from({ length: 7 }, (_, index) =>
  weekdayShort.format(new Date((4 + index) * DAY_MS)),
);

const WORDS = [
  "no",
  "one",
  "two",
  "three",
  "four",
  "five",
  "six",
  "seven",
  "eight",
  "nine",
  "ten",
  "eleven",
  "twelve",
];

/** Small counts are spelled, as they are in a book; larger ones are figures. */
const spell = (n: number) => WORDS[n] ?? String(n);

const date = (day: number) => new Date(day * DAY_MS);

/** Unix day 0 was a Thursday, which puts Monday three days on. */
const weekdayOf = (day: number) => (((day + 3) % 7) + 7) % 7;

const weekStart = (day: number) => day - weekdayOf(day);

function plainMinutes(minutes: number): string {
  return minutes === 1 ? "a minute" : `${minutes} minutes`;
}

function duration(minutes: number): string {
  if (minutes < 60) return plainMinutes(minutes);
  const hours = Math.floor(minutes / 60);
  const rest = minutes % 60;
  if (hours > 1) return `${hours} hours`;
  return rest === 0 ? "an hour" : `an hour and ${plainMinutes(rest)}`;
}

function since(earliest: number, today: number): string {
  const first = date(earliest);
  const now = date(today);
  if (first.getUTCFullYear() !== now.getUTCFullYear()) {
    return `since ${monthAndYear.format(first)}`;
  }
  if (first.getUTCMonth() === now.getUTCMonth()) return `since ${dayAndMonth.format(first)}`;
  return `since ${monthOnly.format(first)}`;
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

/** What the reader has done, in one sentence. */
function opening(log: LogSummary, earliest: number, today: number): string {
  const clauses = [`You have read for ${duration(log.total_minutes)} ${since(earliest, today)}`];
  if (log.books_started === 1) clauses.push("in one book");
  else if (log.books_started > 1) clauses.push(`across ${spell(log.books_started)} books`);
  if (log.books_finished > 0) clauses.push(`and finished ${spell(log.books_finished)}`);
  else if (log.books_started === 1) clauses.push("and not finished it yet");
  else if (log.books_started > 1) clauses.push("and finished none of them yet");
  return `${clauses.join(", ")}.`;
}

function cellLabel(day: number, minutes: number, today: number): string {
  const when = day === today ? "Today" : dateFull.format(date(day));
  return minutes > 0 ? `${when}, ${plainMinutes(minutes)}` : `${when}, no reading`;
}

export interface LogProps {
  /** The book being read, so the way out leads back to it. */
  bookId?: string | null;
  /** Overrides the default way out, for a host that shows this as a page. */
  onClose?: () => void;
}

export function Log({ bookId = null, onClose }: LogProps) {
  const { go } = useShell();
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
    if (log.streak > 1) asides.push(`The longest unbroken run is ${spell(log.streak)} days.`);
    if (chart.todayMinutes > 0) {
      asides.push(`Today you have read for ${plainMinutes(chart.todayMinutes)}.`);
    } else if (chart.todayShown) {
      asides.push("Nothing read today yet.");
    }
  }

  const caption = chart
    ? [
        "Each line is a week, Monday to Sunday.",
        `The longest day here is ${plainMinutes(chart.longest)}, and runs the full width of its column.`,
        chart.todayMinutes > 0 ? "Today is the red rule." : null,
        chart.capped
          ? `Only the last ${MAX_WEEKS} weeks are drawn; the sentence above counts every one.`
          : null,
      ]
        .filter((line): line is string => line !== null)
        .join(" ")
    : "";

  return (
    <main className="log">
      {/* Nothing on this page can be pressed except the way out, so the way
        * out is the one control, and it names where it leads. */}
      <div className="log__head">
        <h1 className="furniture log__title">reading log</h1>
        <Button tone="secondary" onClick={leave}>
          {bookId ? "Back to the book" : "Back to the library"}
        </Button>
      </div>

      {failed && <p className="log__prose">The log could not be read.</p>}

      {log && !chart && (
        <p className="log__prose">
          Nothing recorded yet. Reading is counted while a book is open.
        </p>
      )}

      {log && chart && (
        <>
          <p className="log__prose">{opening(log, chart.earliest, today)}</p>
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
                  week
                </th>
                {WEEKDAYS.map((name, index) => (
                  <th key={index} scope="col" className="furniture log__weekday">
                    {name}
                  </th>
                ))}
                <th scope="col" className="furniture log__unit">
                  minutes
                </th>
              </tr>
            </thead>
            <tbody>
              {chart.weeks.map((week) => (
                <tr key={week.start}>
                  <th scope="row" className="log__label">
                    {dateShort.format(date(week.start))}
                  </th>
                  {week.days.map(({ day, minutes }) => (
                    <td key={day} className="log__day" aria-label={cellLabel(day, minutes, today)}>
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
                  <td className="log__total">{week.total > 0 ? week.total : ""}</td>
                </tr>
              ))}
            </tbody>
          </table>
        </>
      )}
    </main>
  );
}
