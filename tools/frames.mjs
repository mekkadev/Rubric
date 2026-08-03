#!/usr/bin/env node
/* frames.mjs — the frame-timing harness for the page turn.
 *
 * One command, three scenarios, ten numbers each, printed in a fixed format so
 * that two runs can be diffed and the difference read off. Everyone working on
 * the turn runs this, on the same machine, against the same build, so that the
 * figures are comparable to each other and to the baseline in tools/README.md.
 *
 * What it measures, and why those things:
 *
 *   The interval between presented frames. A turn that follows the hand is a
 *   turn whose frames arrive on the display's cadence; every interval past one
 *   display period is a frame the reader did not get. p50 says what the turn
 *   costs when nothing is wrong, p95/p99/max say what it costs when something
 *   is, and the share over 16.7ms (60Hz) and 8.34ms (120Hz) say how often.
 *
 *   Long animation frames, with their blockingDuration, their duration, and
 *   how much of the worst one was style and layout. A long frame is the main
 *   thread holding the frame path.
 *
 *   Forced layout. Element.prototype.getBoundingClientRect and the offsetWidth
 *   getter are counted — those are the two the rules name — and every other
 *   way of asking the engine for a box is counted beside them, by patching
 *   them all before any of the application's own script runs. The counter is
 *   armed only for the window being recorded. Nothing on the frame path may
 *   read layout, so the honest target is zero, and whatever the number is it
 *   explains the rest of the line it is printed on.
 *
 * Each scenario runs three times into fresh contexts and the frames are
 * pooled. Once is not a measurement on a four-core VM.
 *
 * It does not start a server. The caller starts one — the numbers must come
 * from the built application, not from a dev server serving unbundled modules
 * through a transform pipeline — and this refuses to run without it.
 *
 * Usage:
 *   npm run build
 *   npx vite preview --port 4173 --strictPort &
 *   node tools/frames.mjs
 *
 * Flags, all of them for iteration and none of them for a claim:
 *   --port=4173  --only=keys,flick,drag,chapter  --repeat=3  --out=tools/frames.json
 *   --headed
 *
 * The three scenario lines go to stdout and nothing else does, so
 * `node tools/frames.mjs > after.txt` and `diff before.txt after.txt` is the
 * whole comparison. Everything else — progress, warnings, the run's metadata —
 * goes to stderr.
 */

import { createRequire } from "node:module";
import { execFileSync } from "node:child_process";
import http from "node:http";
import fs from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";

const HERE = path.dirname(fileURLToPath(import.meta.url));
const ROOT = path.resolve(HERE, "..");

/* playwright-core is not a dependency of this project and must not become one:
 * a reading application does not ship a browser automation library. It is
 * borrowed from the scratchpad the round is being worked in. */
const PW_ROOT =
  process.env.RUBRIC_PW_ROOT ??
  "/tmp/claude-0/-home-user-web/2843542f-6ed7-5607-845a-094ee00419b0/scratchpad";

const BROWSERS = process.env.RUBRIC_BROWSERS ?? "/opt/pw-browsers";

/* The harness is only comparable if it is the same harness. These are the
 * constants of the experiment and they are not flags. */
const VIEWPORT = { width: 1512, height: 950 };
/* Rasterise at 2x, as the round's first baseline did and as every Mac this
 * product will run on does. It is not a detail: at 1x this VM presents the
 * whole run at a flat 60Hz and the turn looks perfect, which is only a
 * statement about how few pixels it was asked to paint. tools/README.md. */
const DEVICE_SCALE = 2;
const KEY_TURNS = 24;
const KEY_INTERVAL = 420;
const FLICK_GESTURES = 12;
const FLICK_EVENTS = 12;
const FLICK_DELTA = 8; // px per event; 12 x 8 = 96, past the 42px swipe commit
const FLICK_STEP = 10; // ms between events, so a burst spans ~120ms
const FLICK_INTERVAL = 500;
const DRAG_GESTURES = 8;
const DRAG_MOVES = 60;
const DRAG_STEP = 10; // ms between moves, so a drag spans ~600ms
const DRAG_SETTLE = 400;
/* The chapter boundary. End puts the reader on the last leaf of the chapter —
 * a placement, not a turn, and cheap — and the ArrowRight after it is the one
 * turn in the application that runs off the end of the chapter and has to be
 * answered with a chapter nobody has fetched, parsed, set or measured yet. */
const CHAPTER_CROSSINGS = 8;
/** After End, before the crossing turn: long enough that the two do not share
 *  a frame, so what the line reports is the crossing and not the jump. */
const CHAPTER_JUMP = 420;
/** After the crossing turn: the fetch, the parse, the setting and the
 *  measurement of a chapter all have to fit inside this, or the next End lands
 *  on the old one. */
const CHAPTER_SETTLE = 900;
/* Every scenario is run this many times, into fresh contexts, and the frames
 * are pooled. Once is not a measurement on a four-core VM: the tail of a single
 * run of the keys moves between 4ms and 130ms of blocking depending on what
 * else the machine was doing. Three runs is enough that a real regression
 * stands clear of that. */
const RUNS = 3;
/* One frame on the two displays that matter: the 60Hz panel this VM reports,
 * and the 120Hz ProMotion display the product is for. */
const FRAME_60 = 16.7;
const FRAME_120 = 8.34;

const args = new Map();
for (const arg of process.argv.slice(2)) {
  const [key, value] = arg.replace(/^--/, "").split("=");
  args.set(key, value ?? "true");
}
const PORT = Number(args.get("port") ?? 4173);
const OUT = path.resolve(ROOT, args.get("out") ?? "tools/frames.json");
const HEADED = args.get("headed") === "true";
const REPEAT = Math.max(1, Number(args.get("repeat") ?? RUNS));
const ONLY = (args.get("only") ?? "keys,flick,drag,chapter").split(",").map((s) => s.trim());

const note = (...parts) => process.stderr.write(`${parts.join(" ")}\n`);

/* ---- The preview server ------------------------------------------------- */

function reachable(port) {
  return new Promise((resolve) => {
    const request = http.get(
      { host: "127.0.0.1", port, path: "/", timeout: 2000 },
      (response) => {
        response.resume();
        resolve(response.statusCode ?? 0);
      },
    );
    request.on("timeout", () => {
      request.destroy();
      resolve(0);
    });
    request.on("error", () => resolve(0));
  });
}

const status = await reachable(PORT);
if (status === 0) {
  note(`Nothing is answering on http://127.0.0.1:${PORT}.`);
  note("");
  note("This harness measures the built application, and does not build or serve it.");
  note("Start the preview server first, from the project root:");
  note("");
  note("    npm run build");
  note(`    npx vite preview --port ${PORT} --strictPort &`);
  note("");
  note("then run this again.");
  process.exit(2);
}
if (status >= 400) {
  note(`http://127.0.0.1:${PORT}/ answered ${status}, which is not a served application.`);
  note("Check that `npm run build` succeeded and that the preview server is serving dist/.");
  process.exit(2);
}

/* ---- Playwright, borrowed rather than depended on ------------------------ */

let chromium;
try {
  const require = createRequire(path.join(PW_ROOT, "resolve-from-here.cjs"));
  ({ chromium } = require("playwright-core"));
} catch (error) {
  note(`Could not load playwright-core from ${PW_ROOT}.`);
  note("It is deliberately not a dependency of this project. Point the harness at a");
  note("directory that has it installed:  RUBRIC_PW_ROOT=/path/to/scratchpad node tools/frames.mjs");
  note(String(error && error.message ? error.message : error));
  process.exit(2);
}

function findChromium() {
  const candidates = [];
  let entries = [];
  try {
    entries = fs.readdirSync(BROWSERS);
  } catch {
    return null;
  }
  for (const entry of entries) {
    if (!/^chromium-\d+$/.test(entry)) continue;
    const exe = path.join(BROWSERS, entry, "chrome-linux", "chrome");
    if (fs.existsSync(exe)) candidates.push({ build: Number(entry.split("-")[1]), exe });
  }
  candidates.sort((a, b) => b.build - a.build);
  return candidates[0]?.exe ?? null;
}

const executablePath = findChromium();
if (!executablePath) {
  note(`No Chromium under ${BROWSERS} (looking for chromium-<build>/chrome-linux/chrome).`);
  process.exit(2);
}

/* ---- What is installed in the page before the application loads ---------- */

/* This runs as the first script in every document, ahead of the bundle, so
 * that a module which captured `getBoundingClientRect` at import time is still
 * counted. The counters are off until a recording begins. */
function instrument() {
  const COUNTED = [
    "rect",
    "offsetWidth",
    "offsetHeight",
    "computedStyle",
    "getClientRects",
    "rangeRect",
    "offsetOther",
    "clientBox",
    "scrollBox",
  ];
  const state = {
    armed: false,
    recording: false,
    rect: 0,
    offsetWidth: 0,
    offsetHeight: 0,
    computedStyle: 0,
    getClientRects: 0,
    rangeRect: 0,
    offsetOther: 0,
    clientBox: 0,
    scrollBox: 0,
    deltas: [],
    loaf: [],
    from: 0,
    to: 0,
  };
  window.__rubricFrameProbe = state;

  const rect = Element.prototype.getBoundingClientRect;
  Element.prototype.getBoundingClientRect = function getBoundingClientRect() {
    if (state.armed) state.rect += 1;
    return rect.call(this);
  };

  /* The two the rules name are counted as the headline. The rest are counted
   * beside them so that a read cannot be hidden by reaching for a different
   * spelling of the same thing: they all flush layout. */
  const method = (holder, name, key) => {
    if (!holder || typeof holder[name] !== "function") return;
    const original = holder[name];
    holder[name] = function patched(...rest) {
      if (state.armed) state[key] += 1;
      return original.apply(this, rest);
    };
  };
  method(Element.prototype, "getClientRects", "getClientRects");
  method(window.Range && Range.prototype, "getBoundingClientRect", "rangeRect");
  method(window.Range && Range.prototype, "getClientRects", "rangeRect");

  const getter = (holder, name, key) => {
    const descriptor = Object.getOwnPropertyDescriptor(holder, name);
    if (!descriptor || !descriptor.get) return;
    const get = descriptor.get;
    Object.defineProperty(holder, name, {
      configurable: true,
      enumerable: descriptor.enumerable,
      get() {
        if (state.armed) state[key] += 1;
        return get.call(this);
      },
      set: descriptor.set,
    });
  };
  getter(HTMLElement.prototype, "offsetWidth", "offsetWidth");
  getter(HTMLElement.prototype, "offsetHeight", "offsetHeight");
  getter(HTMLElement.prototype, "offsetTop", "offsetOther");
  getter(HTMLElement.prototype, "offsetLeft", "offsetOther");
  getter(Element.prototype, "clientWidth", "clientBox");
  getter(Element.prototype, "clientHeight", "clientBox");
  getter(Element.prototype, "scrollTop", "scrollBox");
  getter(Element.prototype, "scrollHeight", "scrollBox");

  const computed = window.getComputedStyle.bind(window);
  window.getComputedStyle = function getComputedStyle(...rest) {
    if (state.armed) state.computedStyle += 1;
    return computed(...rest);
  };

  try {
    const observer = new PerformanceObserver((list) => {
      for (const entry of list.getEntries()) {
        state.loaf.push({
          start: entry.startTime,
          duration: entry.duration,
          blocking: entry.blockingDuration ?? 0,
          /* Where the frame went. A long frame that is mostly script is one
           * problem; a long frame that is mostly style and layout is this
           * round's problem, and these two marks are what tell them apart. */
          renderStart: entry.renderStart ?? 0,
          styleAndLayoutStart: entry.styleAndLayoutStart ?? 0,
        });
      }
      if (state.loaf.length > 4000) state.loaf.splice(0, state.loaf.length - 4000);
    });
    observer.observe({ type: "long-animation-frame", buffered: true });
    state.observer = observer;
    state.loafSupported = true;
  } catch {
    state.loafSupported = false;
  }

  /* The recorder. One requestAnimationFrame chain, pushing the interval
   * between presented frames, and nothing else: it must not itself be the
   * thing that makes a frame long. */
  window.__rubricFrameProbe.begin = () => {
    state.deltas = [];
    state.loaf = [];
    for (const key of COUNTED) state[key] = 0;
    state.from = 0;
    state.to = 0;
    state.recording = true;
    let previous = 0;
    const step = (now) => {
      if (previous === 0) state.from = now;
      else state.deltas.push(now - previous);
      previous = now;
      if (state.recording) requestAnimationFrame(step);
    };
    requestAnimationFrame(step);
    state.armed = true;
  };

  /* Closing the window and reading it are two steps, with a pause between
   * them: an observer delivers a long frame after the frame, so the last one
   * of a run arrives after the last gesture. Stop, wait, then collect. */
  window.__rubricFrameProbe.stop = () => {
    state.armed = false;
    state.recording = false;
    state.to = performance.now();
  };

  window.__rubricFrameProbe.collect = () => {
    const to = state.to || performance.now();
    return {
      deltas: state.deltas.slice(),
      loaf: state.loaf.filter((e) => e.start >= state.from && e.start <= to),
      loafSupported: state.loafSupported === true,
      forced: {
        getBoundingClientRect: state.rect,
        offsetWidth: state.offsetWidth,
        offsetHeight: state.offsetHeight,
        getComputedStyle: state.computedStyle,
        getClientRects: state.getClientRects,
        rangeRect: state.rangeRect,
        offsetTopLeft: state.offsetOther,
        clientWidthHeight: state.clientBox,
        scrollTopHeight: state.scrollBox,
      },
      window: to - state.from,
      from: state.from,
      to,
    };
  };
}

/* ---- Statistics ---------------------------------------------------------- */

/* Nearest-rank on the sorted sample, index floor(n*q), which is the convention
 * the round's first baseline was taken with. Keep it. */
function percentile(sorted, q) {
  if (sorted.length === 0) return 0;
  return sorted[Math.min(sorted.length - 1, Math.floor(sorted.length * q))];
}

const round2 = (n) => Math.round(n * 100) / 100;
const round1 = (n) => Math.round(n * 10) / 10;

/** Pool the runs of one scenario. Frame intervals from identical runs are one
 *  sample; counts add; the worst is the worst of any of them. */
function summarise(name, samples) {
  const sample = {
    deltas: samples.flatMap((s) => s.deltas),
    loaf: samples.flatMap((s) => s.loaf),
    loafSupported: samples.every((s) => s.loafSupported),
    window: samples.reduce((total, s) => total + s.window, 0),
    forced: Object.fromEntries(
      Object.keys(samples[0].forced).map((key) => [
        key,
        samples.reduce((n, s) => n + s.forced[key], 0),
      ]),
    ),
  };
  const deltas = sample.deltas.filter((d) => d > 0);
  const sorted = [...deltas].sort((a, b) => a - b);
  const over = (limit) => sorted.filter((d) => d > limit).length;
  const share = (n) => (sorted.length ? round1((n * 100) / sorted.length) : 0);
  const over16 = over(FRAME_60);
  const over8 = over(FRAME_120);
  /* A frame the display did not get. Counting frames over 16.7ms alone is
   * blunt on this VM: a healthy 60Hz tick is reported as 16.7 or 16.8 by turns,
   * so half of a flawless run lands over the line. Half again past the observed
   * cadence is the honest count of a dropped frame, whatever the cadence is. */
  const p50 = percentile(sorted, 0.5);
  const dropped = p50 > 0 ? sorted.filter((d) => d > p50 * 1.5).length : 0;
  const forced = sample.forced;
  return {
    scenario: name,
    runs: samples.length,
    frames: sorted.length,
    p50: round2(p50),
    p95: round2(percentile(sorted, 0.95)),
    p99: round2(percentile(sorted, 0.99)),
    max: round2(sorted.at(-1) ?? 0),
    over16_7: over16,
    over16_7_share: share(over16),
    over8_34: over8,
    over8_34_share: share(over8),
    dropped,
    dropped_share: share(dropped),
    longAnimationFrames: sample.loaf.length,
    /* blockingDuration only counts the part of a task past 50ms, so a frame
     * that is long because of many medium pieces of work reports zero. The
     * duration of the worst long frame is printed beside it for that reason:
     * on this application, with real key events, the blocking figure is
     * usually 0 and the duration is the number that moves. */
    worstBlocking: round2(Math.max(0, ...sample.loaf.map((e) => e.blocking))),
    worstLongFrame: round2(Math.max(0, ...sample.loaf.map((e) => e.duration))),
    /* How much of the worst long frame was style and layout — the work this
     * round is trying to get off the frame path altogether. */
    worstStyleAndLayout: round2(
      Math.max(
        0,
        ...sample.loaf.map((e) =>
          e.styleAndLayoutStart > 0 ? e.start + e.duration - e.styleAndLayoutStart : 0,
        ),
      ),
    ),
    /* Forced layout during the recorded window. The headline number is the one
     * the rules name — getBoundingClientRect and offsetWidth — with the rest
     * broken out beside it. */
    forcedLayout: forced.getBoundingClientRect + forced.offsetWidth,
    /* Every counted way of asking the engine for a box, added up. Ranges are
     * in here, and on this application they are most of it. */
    layoutReads: Object.values(forced).reduce((a, b) => a + b, 0),
    forcedLayoutPerRun: round1((forced.getBoundingClientRect + forced.offsetWidth) / samples.length),
    forcedLayoutDetail: forced,
    windowMs: round2(sample.window),
    loafSupported: sample.loafSupported,
    deltas: deltas.map(round2),
    loaf: sample.loaf.map((e) => ({
      start: round2(e.start),
      duration: round2(e.duration),
      blocking: round2(e.blocking),
      renderStart: round2(e.renderStart),
      styleAndLayout:
        e.styleAndLayoutStart > 0 ? round2(e.start + e.duration - e.styleAndLayoutStart) : 0,
    })),
  };
}

const pad = (s, n) => String(s).padEnd(n);
const num = (n, places, width) => String(n.toFixed(places)).padStart(width);
const int = (n, width) => String(n).padStart(width);

/** One line per scenario, fixed columns, so two runs diff cleanly. */
function line(s) {
  return [
    pad(s.scenario, 6),
    `runs=${int(s.runs, 1)}`,
    `frames=${int(s.frames, 4)}`,
    `p50=${num(s.p50, 2, 6)}`,
    `p95=${num(s.p95, 2, 6)}`,
    `p99=${num(s.p99, 2, 6)}`,
    `max=${num(s.max, 2, 7)}`,
    `over16.7=${int(s.over16_7, 4)}/${num(s.over16_7_share, 1, 5)}%`,
    `over8.34=${int(s.over8_34, 4)}/${num(s.over8_34_share, 1, 5)}%`,
    `drop=${int(s.dropped, 4)}/${num(s.dropped_share, 1, 5)}%`,
    `loaf=${int(s.longAnimationFrames, 3)}`,
    `block=${num(s.worstBlocking, 1, 6)}`,
    `long=${num(s.worstLongFrame, 1, 6)}`,
    `s&l=${num(s.worstStyleAndLayout, 1, 6)}`,
    `layout=${int(s.forcedLayout, 5)}`,
    `reads=${int(s.layoutReads, 5)}`,
  ].join(" ");
}

/* ---- Opening a book ------------------------------------------------------ */

/** The reading page, with a book actually set on it. */
async function openBook(page) {
  await page.goto(`http://127.0.0.1:${PORT}/`, { waitUntil: "load" });
  await page.waitForSelector(".index-list, .hero", { timeout: 20000 });

  /* The library's one primary control. `exact` matters: the rail's own buttons
   * carry labels that a loose match on "reading" also finds. */
  const hero = page.getByRole("button", { name: /^(Continue|Start) reading$/ }).first();
  if ((await hero.count()) > 0) await hero.click();
  else await page.locator(".index-list li button, .shelf button").first().click();

  /* Set, not merely mounted: the flow has prose in it and the folios have been
   * written, which is the paginator's own statement that the book is laid out. */
  await page.waitForFunction(
    () => {
      const flow = document.querySelector(".reader__flow");
      const folios = [...document.querySelectorAll(".reader__folio")];
      return !!flow && (flow.textContent ?? "").length > 200 && folios.some((f) => f.textContent);
    },
    null,
    { timeout: 30000 },
  );
  await page.evaluate(() => document.fonts.ready);
  await page.waitForTimeout(1200);
  return folio(page);
}

const folio = (page) =>
  page.evaluate(() =>
    [...document.querySelectorAll(".reader__folio")].map((f) => f.textContent).join("/"),
  );

/** What the running head says the chapter is. The folio cannot answer for the
 *  chapter scenario: every chapter opens on its first leaf, so a run that
 *  crossed eight boundaries ends showing the same folio it started with. */
const heading = (page) =>
  page.evaluate(() => document.querySelector(".running-head__chapter")?.textContent ?? "");

const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

/* ---- Driving the pointer -------------------------------------------------
 *
 * Playwright's own mouse API awaits each event, and Chromium answers a wheel
 * or a move only once the renderer has taken it — about 32ms a piece here.
 * Twelve of those is a third of a second, and a burst meant to last 120ms
 * arrives as a slow trickle the application's own gesture timer discards. So
 * the raw CDP command is sent and not awaited, paced by a local clock, and the
 * whole batch is settled at the end. The events then reach the page at the
 * spacing a trackpad would send them at, and the browser coalesces them as it
 * would coalesce a real hand's.
 *
 * Deltas are divided by the device scale, because Chromium multiplies a
 * dispatched wheel delta by it while leaving coordinates in CSS pixels; what
 * the application sees is then the travel intended, in the units it reasons in.
 */
class Hand {
  constructor(cdp) {
    this.cdp = cdp;
    this.pending = [];
  }
  send(params) {
    this.pending.push(this.cdp.send("Input.dispatchMouseEvent", params));
  }
  move(x, y, held = false) {
    this.send({
      type: "mouseMoved",
      x,
      y,
      button: held ? "left" : "none",
      buttons: held ? 1 : 0,
      pointerType: "mouse",
    });
  }
  down(x, y) {
    this.send({
      type: "mousePressed",
      x,
      y,
      button: "left",
      buttons: 1,
      clickCount: 1,
      pointerType: "mouse",
    });
  }
  up(x, y) {
    this.send({
      type: "mouseReleased",
      x,
      y,
      button: "left",
      buttons: 0,
      clickCount: 1,
      pointerType: "mouse",
    });
  }
  wheel(x, y, deltaX, deltaY) {
    this.send({
      type: "mouseWheel",
      x,
      y,
      deltaX: deltaX / DEVICE_SCALE,
      deltaY: deltaY / DEVICE_SCALE,
      pointerType: "mouse",
    });
  }
  /** Let everything sent so far be acknowledged. Never called mid-gesture. */
  async settle() {
    const pending = this.pending;
    this.pending = [];
    await Promise.all(pending);
  }
}

/* ---- The scenarios ------------------------------------------------------- */

/** 24 turns by ArrowRight, 420ms apart. Real key events, not synthesised ones:
 *  a dispatched KeyboardEvent skips the browser's own input path. */
async function keys(page) {
  const deadline = Date.now();
  for (let i = 0; i < KEY_TURNS; i++) {
    await page.keyboard.press("ArrowRight");
    const next = deadline + (i + 1) * KEY_INTERVAL;
    const wait = next - Date.now();
    if (wait > 0) await sleep(wait);
  }
}

/** 12 trackpad-style flicks: each a burst of horizontal wheel events over
 *  ~120ms, 500ms apart, which is one committed turn per flick. */
async function flick(page, hand) {
  const box = await frameBox(page);
  const x = box.x + box.width / 2;
  const y = box.y + box.height / 2;
  hand.move(x, y);
  await hand.settle();
  for (let g = 0; g < FLICK_GESTURES; g++) {
    const started = Date.now();
    for (let e = 0; e < FLICK_EVENTS; e++) {
      hand.wheel(x, y, FLICK_DELTA, 0);
      const wait = started + (e + 1) * FLICK_STEP - Date.now();
      if (wait > 0) await sleep(wait);
    }
    await hand.settle();
    const rest = started + FLICK_INTERVAL - Date.now();
    if (rest > 0) await sleep(rest);
  }
}

/** 8 slow pointer drags across the page, 60 moves each. The point is the
 *  gesture path — every move is a frame the hand is asking to be followed —
 *  not whatever animation runs when the gesture is let go. */
async function drag(page, hand) {
  const box = await frameBox(page);
  const from = box.x + box.width * 0.78;
  const to = box.x + box.width * 0.22;
  const y = box.y + box.height * 0.55;
  for (let g = 0; g < DRAG_GESTURES; g++) {
    hand.move(from, y);
    hand.down(from, y);
    await hand.settle();
    const started = Date.now();
    for (let m = 1; m <= DRAG_MOVES; m++) {
      hand.move(from + ((to - from) * m) / DRAG_MOVES, y, true);
      const wait = started + m * DRAG_STEP - Date.now();
      if (wait > 0) await sleep(wait);
    }
    await hand.settle();
    hand.up(to, y);
    await hand.settle();
    await sleep(DRAG_SETTLE);
    /* A drag across prose that no gesture handler claims leaves a selection
     * behind, and the next drag would begin inside it. Clear it so every
     * gesture in the run starts from the same state. */
    await page.evaluate(() => window.getSelection()?.removeAllRanges());
  }
}

/** 8 crossings of a chapter boundary: End to the last leaf of the chapter, then
 *  one ArrowRight off the end of it.
 *
 *  This is the only scenario in which the reader waits for the engine. The other
 *  three turn inside a chapter that is already fetched, parsed, set and
 *  measured; this one asks, mid-turn, for a chapter that is none of those
 *  things, and everything that answer costs — the fetch, the parse into the two
 *  coordinate tables, the marks, the innerHTML, the re-measurement and the
 *  search for every leaf's first character — lands on the frame path of a turn
 *  the reader has already begun. */
async function chapter(page) {
  for (let i = 0; i < CHAPTER_CROSSINGS; i++) {
    await page.keyboard.press("End");
    await sleep(CHAPTER_JUMP);
    await page.keyboard.press("ArrowRight");
    await sleep(CHAPTER_SETTLE);
  }
}

async function frameBox(page) {
  for (const selector of [".reader__frame", ".reader__scroll", ".reader"]) {
    const box = await page.locator(selector).first().boundingBox();
    if (box && box.width > 0) return box;
  }
  throw new Error("the reading page has no box to gesture across");
}

const SCENARIOS = { keys, flick, drag, chapter };

/** How each scenario proves it moved the reader at all, read before and after.
 *  The folio answers for a turn inside a chapter; only the running head answers
 *  for a crossing. */
const MOVED = { chapter: heading };

/** …and what to say when it did not. */
const STILL = { chapter: "the running head did not change — this crossed no chapter boundary" };

/* ---- The run ------------------------------------------------------------- */

const browser = await chromium.launch({
  executablePath,
  headless: !HEADED,
  args: [
    "--no-sandbox",
    /* A backgrounded renderer stops presenting frames, which would read as a
     * fast turn. Keep the page live for the whole run. */
    "--disable-background-timer-throttling",
    "--disable-backgrounding-occluded-windows",
    "--disable-renderer-backgrounding",
    "--enable-gpu-rasterization",
    `--force-device-scale-factor=${DEVICE_SCALE}`,
  ],
});

const meta = {
  when: new Date().toISOString(),
  commit: gitCommit(),
  chromium: browser.version(),
  executablePath,
  node: process.version,
  viewport: VIEWPORT,
  deviceScaleFactor: DEVICE_SCALE,
  runsPerScenario: REPEAT,
  url: `http://127.0.0.1:${PORT}/`,
  scenarios: {
    keys: { turns: KEY_TURNS, intervalMs: KEY_INTERVAL },
    flick: {
      gestures: FLICK_GESTURES,
      eventsPerGesture: FLICK_EVENTS,
      deltaX: FLICK_DELTA,
      burstMs: FLICK_EVENTS * FLICK_STEP,
      intervalMs: FLICK_INTERVAL,
    },
    drag: {
      gestures: DRAG_GESTURES,
      movesPerGesture: DRAG_MOVES,
      dragMs: DRAG_MOVES * DRAG_STEP,
      settleMs: DRAG_SETTLE,
    },
    chapter: {
      crossings: CHAPTER_CROSSINGS,
      jumpMs: CHAPTER_JUMP,
      settleMs: CHAPTER_SETTLE,
    },
  },
};

note(`# rubric frames — ${meta.when}`);
note(
  `# commit ${meta.commit}  chromium ${meta.chromium}  ` +
    `${VIEWPORT.width}x${VIEWPORT.height} @${DEVICE_SCALE}x`,
);

const results = [];
const lines = [];
try {
  for (const name of ONLY) {
    const scenario = SCENARIOS[name];
    if (!scenario) {
      note(`# no scenario called ${name}; known: ${Object.keys(SCENARIOS).join(", ")}`);
      continue;
    }
    const moved = MOVED[name] ?? folio;
    const samples = [];
    const errors = [];
    const folios = [];
    for (let run = 0; run < REPEAT; run++) {
      /* A fresh context per run. The mock engine keeps a session's progress in
       * memory, so this is what makes every run start on page one of the same
       * book — and it keeps one run's garbage out of the next. */
      const context = await browser.newContext({ viewport: VIEWPORT });
      await context.addInitScript(instrument);
      const page = await context.newPage();
      page.on("pageerror", (error) => errors.push(error.message));
      const cdp = await context.newCDPSession(page);

      note(`# ${name} ${run + 1}/${REPEAT}: opening the book`);
      let before;
      try {
        await openBook(page);
        before = await moved(page);
      } catch (error) {
        note("# could not get a book onto the reading page.");
        note("# The library did not offer a book to open, or the paginator never set one.");
        note(`# ${error && error.message ? error.message.split("\n")[0] : error}`);
        throw error;
      }

      await page.evaluate(() => window.__rubricFrameProbe.begin());
      await scenario(page, new Hand(cdp));
      await page.evaluate(() => window.__rubricFrameProbe.stop());
      await sleep(150);
      samples.push(await page.evaluate(() => window.__rubricFrameProbe.collect()));
      folios.push([before, await moved(page)]);
      await context.close();
    }

    const summary = summarise(name, samples);
    summary.folios = folios;
    summary.turned = folios.every(([before, after]) => before !== after);
    summary.pageErrors = errors;
    results.push(summary);
    lines.push(line(summary));
    process.stdout.write(`${line(summary)}\n`);
    if (!summary.turned) {
      note(`# ${name}: ${STILL[name] ?? "the folio did not change — this gesture turned no page"}`);
    }
    if (!summary.loafSupported) {
      note(`# ${name}: this engine has no long-animation-frame; loaf and block are 0`);
    }
    for (const error of [...new Set(errors)].slice(0, 3)) note(`# ${name}: page error: ${error}`);
  }
} finally {
  await browser.close();
}

if (results.length === 0) {
  note(
    `# nothing ran, so nothing was written; known scenarios: ${Object.keys(SCENARIOS).join(", ")}`,
  );
  process.exit(2);
}

fs.writeFileSync(
  OUT,
  `${JSON.stringify(
    {
      meta,
      lines,
      scenarios: Object.fromEntries(results.map((r) => [r.scenario, r])),
    },
    null,
    2,
  )}\n`,
);
const shown = path.relative(ROOT, OUT);
note(`# raw numbers written to ${shown.startsWith("..") ? OUT : shown}`);
if (results.length < Object.keys(SCENARIOS).length) {
  note(`# it now holds only ${results.map((r) => r.scenario).join(", ")} — a partial run`);
}

function gitCommit() {
  try {
    return execFileSync("git", ["rev-parse", "--short", "HEAD"], {
      cwd: ROOT,
      encoding: "utf8",
    }).trim();
  } catch {
    return "unknown";
  }
}
