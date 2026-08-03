/* The gesture that turns a page: the hand, then the spring.
 *
 * A turn is one continuous motion with two owners. While the reader's finger or
 * the trackpad is moving, the page is theirs — it goes exactly as far as they
 * take it, at their speed, one pixel of page for one pixel of hand. The moment
 * they let go the page is the spring's, carrying the speed the hand gave it,
 * and it either finishes the turn or comes back. There is no third state, no
 * cancelled animation, and no snap: if a new gesture begins while the spring is
 * running it takes the page over exactly where it is and at exactly the speed
 * it had, because that is what happens when you catch a moving object.
 *
 * WHAT THIS FILE MAY DO IN A FRAME
 *
 * One thing: hand a number to `write`, once, from a `requestAnimationFrame`
 * callback. It never reads a box, a width, a style or a scroll position — the
 * page width comes in as a number the caller already knows (or, failing that,
 * from a ResizeObserver, which reports a size layout has already computed
 * rather than asking for one). It never touches React state while a gesture is
 * live: `onTurn` fires from a pointer-up, a wheel event or a timer, all of them
 * outside the frame path, and everything else the hook knows lives in one
 * mutable object behind a ref. A render during a turn is not merely slow, it is
 * a different turn, because React's work lands between the hand and the glass.
 *
 * The caller writes the transform. It is handed an offset in pixels and must
 * put it into `translate3d(...)` — or into a `translate` — and write nothing
 * else. That is the contract that keeps the turn on the compositor.
 *
 * THE COORDINATE
 *
 * `offset` is the surface's own translation, in pixels, relative to wherever
 * the page it is showing normally sits. Negative is the direction of the next
 * page, because the paper moves left as you go forward; positive is the way
 * back. A turn commits at ±one width, and the caller is told at that moment,
 * not at the end of the animation: it re-anchors the surface on the new page,
 * the hook shifts its own coordinate by the same width in the same frame, and
 * the spring carries on from where it was towards zero. Nothing on screen
 * moves at the changeover, which is the point — the page slides once, and the
 * turn is committed early enough that the reader's next gesture is already
 * about the new page.
 *
 * THE TRACKPAD IS THE SAME PATH
 *
 * Two fingers arrive as a stream of wheel deltas with no beginning and no end,
 * so the beginning is the first delta and the end is a pause: 140ms without an
 * event is a hand that has stopped. Speed is read across the last 80ms of
 * samples and measured at the last event, not at the pause — otherwise every
 * flick would be judged as a hand that had come to a standstill, and no flick
 * would ever turn a page. A real wheel is a different animal in the same
 * clothing: a few large, discrete, vertical deltas. Those are counted rather
 * than followed, one notch to one page, and the spring runs the whole turn.
 *
 * WHAT THE CALLER HAS TO SUPPLY
 *
 * `width`, one leaf of travel in pixels, which it has already measured for its
 * own layout; `canTurn`, whether there is anywhere to go that way — false at
 * the two ends of the book, and the pull rubber-bands instead; `onTurn`, which
 * actually moves the page; and `write`. On touch the surface needs
 * `touch-action: pan-y` in CSS, or the browser will claim the horizontal pan
 * before this ever sees it.
 */

import { useEffect, useRef } from "react";
import {
  EDGE_SPRING,
  TURN_SPRING,
  advance,
  atRest,
  confine,
  decide,
  motion,
  retarget,
  rubberBand,
  rubberBandInverse,
  type Motion,
  type SpringParams,
} from "../lib/physics";

/** Forward is the next page and is a negative offset; back is the previous. */
export type TurnDirection = -1 | 1;

/** Who is moving the page this frame. */
export type TurnPhase = "hand" | "spring";

export interface TurnGestureOptions {
  /** The element gestures are read from. Read once, when the hook attaches. */
  surface: { current: HTMLElement | null };
  /** One leaf of travel in pixels — a page and the gap after it, both pages on
   * a spread. The caller has this from its own layout; the hook must never go
   * and measure it. Left out, the surface's own width is observed instead,
   * which is a fallback and not as good. */
  width?: number;
  /** Put this offset on the surface, as a transform and as nothing else.
   * Called at most once a frame, always from a frame callback. */
  write: (offset: number, phase: TurnPhase) => void;
  /** The turn is committed: move the page. Called from the event that ended
   * the gesture, never from a frame callback, so React state belongs here. */
  onTurn: (direction: TurnDirection) => void;
  /** Whether there is anywhere to go that way. A chapter that ends is still
   * somewhere to go; the front of the first chapter and the back of the last
   * are not, and a pull that way is rubber-banded instead. */
  canTurn?: (direction: TurnDirection) => boolean;
  /** The page has come to rest. Somewhere to drop a compositor hint — and the
   * only thing that should be done there. */
  onRest?: () => void;
  /** Whether a pointer begins a turn. The default takes touch and pen and
   * leaves the mouse alone, because a left-drag across prose is how a reader
   * selects a passage to keep, and a page that turned instead would take that
   * away. A caller that knows the drag began somewhere unselectable — the
   * margin, a fixed page — says so here. */
  claim?: (event: PointerEvent) => boolean;
  enabled?: boolean;
  /** Overrides for the two springs, for a caller that would rather derive them
   * from the token that names the turn's duration. */
  spring?: SpringParams;
  edgeSpring?: SpringParams;
}

export interface TurnGesture {
  /** Turn without a gesture — an arrow key, a click in the margin, a wheel
   * notch — under the same spring. False if there is nowhere to go, or if a
   * hand is on the page, in which case nothing happened. */
  turn: (direction: TurnDirection) => boolean;
  /** Whether the hand or the spring currently owns the offset. A caller about
   * to re-lay the page out should look at this first. */
  busy: () => boolean;
  /** Where the page is, in the caller's own coordinate. */
  offset: () => number;
  /** Stop everything and put the page back at zero, in one write. For a
   * re-measure, a chapter change, or anything else that makes the offset mean
   * something different than it did. */
  reset: () => void;
}

/** The gesture with the wiring it needs to a real element. `attach` returns its
 * own undo, as an effect wants. */
export type TurnEngine = TurnGesture & { attach: (element: HTMLElement) => () => void };

/* ---- The constants of the gesture ---------------------------------------- */

/** A pointer that has not gone this far across is a tap, not a turn. Absorbed
 * rather than added, so claiming the gesture does not jump the page. */
const SLOP = 6;
/** A pause this long ends a two-finger gesture: a trackpad has no "up". */
const GESTURE_END = 140;
/** A vertical delta at least this large is a mouse wheel, not a trackpad. */
const NOTCH = 40;
/** One notch, one page: a wheel cannot turn again until this has passed. */
const NOTCH_REST = 90;
/** Speed is read across this much of the recent past. Two events are noise —
 * one slow frame and a flick reads as a standstill, or the other way about. */
const SPEED_WINDOW = 80;
/** And across at least this much of it, or it is a division by nearly zero. */
const SPEED_SPAN = 8;
/** Positions kept for that reading. Six at 120Hz is 50ms of hand. */
const SAMPLES = 6;

interface State {
  motion: Motion;
  /** How far the hand has gone, before the band takes its share of it. */
  travel: number;
  /** Which end the page is being pulled past, if either. */
  band: -1 | 0 | 1;
  /** Where the page was when this gesture caught it. */
  origin: number;
  hand: "none" | "pointer" | "wheel";
  pointer: number;
  /** Set when a pointer is down but has not yet earned the page. */
  watching: boolean;
  fromX: number;
  fromY: number;
  base: number;
  frame: number;
  /** Timestamp of the previous spring step; zero means the next frame only
   * starts the clock. */
  clock: number;
  idle: number;
  notch: number;
  last: number;
  /** Speed taken over from a spring that a new gesture caught. */
  carry: number;
  times: number[];
  places: number[];
  count: number;
  written: number;
  spring: SpringParams;
  low: number;
  high: number;
}

function blank(): State {
  return {
    motion: motion(0),
    travel: 0,
    band: 0,
    origin: 0,
    hand: "none",
    pointer: -1,
    watching: false,
    fromX: 0,
    fromY: 0,
    base: 0,
    frame: 0,
    clock: 0,
    idle: 0,
    // No notch has been taken, rather than one at the beginning of time.
    notch: -Infinity,
    last: 0,
    carry: 0,
    times: new Array<number>(SAMPLES).fill(0),
    places: new Array<number>(SAMPLES).fill(0),
    count: 0,
    written: 0,
    spring: TURN_SPRING,
    low: -Infinity,
    high: Infinity,
  };
}

/**
 * The gesture, without React.
 *
 * `read` gives it the current options — a hook hands it a ref, so the engine is
 * built once and never has to be rebuilt when a caller re-renders with a new
 * closure. Everything below this line runs on events and on frames.
 */
export function createTurnEngine(read: () => TurnGestureOptions): TurnEngine {
  const s = blank();
  let reduced: MediaQueryList | null = null;
  let element: HTMLElement | null = null;
  /** Only ever what a ResizeObserver reported, and only when no width was
   * given. */
  let observed = 0;

  const widthOf = (): number => {
    const given = read().width;
    return given !== undefined && given > 0 ? given : observed;
  };

  const allowed = (direction: TurnDirection): boolean => read().canTurn?.(direction) ?? true;

  const put = (offset: number, phase: TurnPhase): void => {
    if (offset === s.written) return;
    s.written = offset;
    read().write(offset, phase);
  };

  /* ---- Speed ------------------------------------------------------------- */

  const sample = (at: number, place: number): void => {
    const i = s.count % SAMPLES;
    s.times[i] = at;
    s.places[i] = place;
    s.count++;
    s.last = at;
  };

  /** The hand's speed in pixels a second, read across the last SPEED_WINDOW of
   * samples rather than off the last two events, which is noise. `at` is when
   * the gesture ended: a pointer-up now, a trackpad at its final event. */
  const speed = (at: number): number => {
    const held = Math.min(s.count, SAMPLES);
    if (held === 0) return s.carry;
    const newest = (s.count - 1) % SAMPLES;
    const tNew = s.times[newest] ?? at;
    const xNew = s.places[newest] ?? 0;
    // A hand that stopped before it let go has no speed to give.
    if (at - tNew > SPEED_WINDOW) return 0;
    let tOld = tNew;
    let xOld = xNew;
    for (let k = 1; k < held; k++) {
      const i = (s.count - 1 - k) % SAMPLES;
      const t = s.times[i] ?? 0;
      if (tNew - t > SPEED_WINDOW) break;
      tOld = t;
      xOld = s.places[i] ?? 0;
    }
    const span = tNew - tOld;
    if (span < SPEED_SPAN) return s.carry;
    return ((xNew - xOld) / span) * 1000;
  };

  /* ---- The frame --------------------------------------------------------- */

  const pump = (): void => {
    if (s.frame === 0) s.frame = requestAnimationFrame(frame);
  };

  function frame(now: number): void {
    s.frame = 0;
    if (s.hand !== "none") {
      // The hand owns the page; the next event asks for the next frame.
      put(s.motion.position, "hand");
      return;
    }
    if (s.clock === 0) {
      // Only start the clock: the first timestamp can predate the release.
      s.clock = now;
      s.frame = requestAnimationFrame(frame);
      return;
    }
    const dt = now - s.clock;
    s.clock = now;
    advance(s.motion, dt, s.spring);
    confine(s.motion, s.low, s.high);
    if (atRest(s.motion)) {
      s.motion.position = s.motion.target;
      s.motion.velocity = 0;
      put(s.motion.position, "spring");
      read().onRest?.();
      return;
    }
    put(s.motion.position, "spring");
    s.frame = requestAnimationFrame(frame);
  }

  const settle = (spring: SpringParams, low: number, high: number): void => {
    s.spring = spring;
    s.low = low;
    s.high = high;
    s.clock = 0;
    if (reduced === null && typeof window !== "undefined" && window.matchMedia) {
      reduced = window.matchMedia("(prefers-reduced-motion: reduce)");
    }
    if (reduced?.matches || atRest(s.motion)) {
      // A reader who has asked for no motion is asking for the page, not for a
      // faster spring.
      cancelAnimationFrame(s.frame);
      s.frame = 0;
      s.motion.position = s.motion.target;
      s.motion.velocity = 0;
      put(s.motion.position, "spring");
      read().onRest?.();
      return;
    }
    pump();
  };

  /* ---- Taking the page over ---------------------------------------------- */

  /** Catch whatever is moving. Position and speed carry into the new gesture,
   * so a page caught mid-flight keeps going at the speed it had. */
  const grab = (at: number): void => {
    cancelAnimationFrame(s.frame);
    s.frame = 0;
    s.clock = 0;
    s.carry = s.motion.velocity;
    s.origin = s.motion.position;
    const width = widthOf();
    s.travel =
      s.band !== 0 && width > 0
        ? rubberBandInverse(s.motion.position, width)
        : s.motion.position;
    s.count = 0;
    sample(at, s.motion.position);
  };

  /** Follow the hand. `travel` is the hand's own distance from where the
   * gesture began; what the page shows is that, or the band's share of it at an
   * end of the book. */
  const follow = (travel: number, at: number): void => {
    const width = widthOf();
    s.travel = travel;
    s.band = 0;
    let position = travel;
    if (width > 0 && travel !== 0) {
      const direction: TurnDirection = travel < 0 ? 1 : -1;
      if (!allowed(direction)) {
        s.band = travel < 0 ? -1 : 1;
        position = rubberBand(travel, width);
      }
    }
    s.motion.position = position;
    s.motion.target = position;
    sample(at, position);
    pump();
  };

  /** Let go. `at` is the moment the hand stopped being on the page. */
  const release = (at: number): void => {
    const width = widthOf();
    const velocity = speed(at);
    const band = s.band;
    s.hand = "none";
    s.watching = false;
    s.pointer = -1;
    s.carry = 0;
    s.count = 0;
    s.band = 0;
    s.motion.velocity = velocity;
    retarget(s.motion, 0);

    /* Judged on what this gesture did, not on where the page happens to be:
     * a second flick that arrives while the first turn is still sliding in
     * started from a page part way home, and it is still a whole flick. Where
     * the page is decides how far it now has to travel, which is `commit`'s
     * arithmetic and not this one's. */
    const committed = band !== 0 ? 0 : decide(s.motion.position - s.origin, velocity, width);
    if (committed !== 0) {
      commit(committed < 0 ? 1 : -1, width);
      return;
    }
    s.travel = s.motion.position;
    settle(
      band !== 0 ? (read().edgeSpring ?? EDGE_SPRING) : (read().spring ?? TURN_SPRING),
      band > 0 ? 0 : -Infinity,
      band < 0 ? 0 : Infinity,
    );
  };

  /** Move the page, shift the coordinate under it by the same width, and let
   * the spring finish. The two happen together, so nothing on screen moves at
   * the changeover. */
  const commit = (direction: TurnDirection, width: number): void => {
    s.motion.position += direction * width;
    retarget(s.motion, 0);
    s.travel = s.motion.position;
    s.band = 0;
    read().onTurn(direction);
    /* The caller has just re-anchored the surface on the new page. Write the
     * offset that keeps the same pixels on the glass before this task ends,
     * or the reader sees one frame of the page without it. */
    put(s.motion.position, "spring");
    settle(read().spring ?? TURN_SPRING, -Infinity, Infinity);
  };

  /* ---- The events -------------------------------------------------------- */

  const live = (): boolean => read().enabled !== false;

  const onDown = (event: PointerEvent): void => {
    if (!live() || event.button !== 0 || s.hand === "wheel") return;
    const claim = read().claim ?? ((e: PointerEvent) => e.pointerType !== "mouse");
    if (!claim(event)) return;
    // Nothing is taken over yet: a tap that never moves must not stop a turn
    // that is already running.
    s.watching = true;
    s.pointer = event.pointerId;
    s.fromX = event.clientX;
    s.fromY = event.clientY;
  };

  const onMove = (event: PointerEvent): void => {
    if (!s.watching || event.pointerId !== s.pointer) return;
    const now = performance.now();
    if (s.hand !== "pointer") {
      const dx = event.clientX - s.fromX;
      const dy = event.clientY - s.fromY;
      if (Math.abs(dx) < SLOP) return;
      if (Math.abs(dy) > Math.abs(dx)) {
        // Up and down the page is not this gesture. Let it go.
        s.watching = false;
        return;
      }
      s.hand = "pointer";
      grab(now);
      s.base = s.travel;
      /* The slop is subtracted from the gesture, not from this move: the page
       * starts six pixels behind the hand and then keeps up with it exactly.
       * Taking the whole first move instead would be silent for a slow hand
       * and would leave a fast one — where the first move can be fifty pixels
       * — dragging the page a hand's length behind it for the rest of the
       * gesture. */
      s.fromX += dx < 0 ? -SLOP : SLOP;
      element?.setPointerCapture(event.pointerId);
    }
    follow(s.base + (event.clientX - s.fromX), now);
  };

  const onUp = (event: PointerEvent): void => {
    if (event.pointerId !== s.pointer) return;
    if (s.hand !== "pointer") {
      s.watching = false;
      s.pointer = -1;
      return;
    }
    release(performance.now());
  };

  const onWheel = (event: WheelEvent): void => {
    if (!live() || s.hand === "pointer") return;
    const horizontal = Math.abs(event.deltaX) > Math.abs(event.deltaY);
    const delta = horizontal ? event.deltaX : event.deltaY;
    if (delta === 0) return;
    const width = widthOf();
    if (width <= 0) return;
    event.preventDefault();
    const now = performance.now();

    // A wheel notch is a page. Pixel deltas from a trackpad arrive small and
    // continuous; a wheel's are large, discrete and vertical.
    if (!horizontal && (event.deltaMode !== 0 || Math.abs(delta) >= NOTCH)) {
      if (s.hand === "wheel" || now - s.notch < NOTCH_REST) return;
      s.notch = now;
      turn(delta > 0 ? 1 : -1);
      return;
    }

    if (s.hand !== "wheel") {
      s.hand = "wheel";
      grab(now);
    }
    // Two fingers moving the paper left are a delta to the right.
    follow(s.travel - delta, now);
    window.clearTimeout(s.idle);
    s.idle = window.setTimeout(() => {
      if (s.hand !== "wheel") return;
      // Measured at the last event, not at the pause that ended the gesture:
      // a flick is fast right up to the moment it stops arriving.
      release(s.last);
    }, GESTURE_END);
  };

  /* ---- The public part --------------------------------------------------- */

  function turn(direction: TurnDirection): boolean {
    if (s.hand === "pointer") return false;
    const width = widthOf();
    if (width <= 0 || !allowed(direction)) return false;
    if (s.hand === "wheel") {
      s.hand = "none";
      window.clearTimeout(s.idle);
    }
    cancelAnimationFrame(s.frame);
    s.frame = 0;
    s.carry = 0;
    s.count = 0;
    commit(direction, width);
    return true;
  }

  const reset = (): void => {
    cancelAnimationFrame(s.frame);
    window.clearTimeout(s.idle);
    s.frame = 0;
    s.idle = 0;
    s.hand = "none";
    s.watching = false;
    s.pointer = -1;
    s.band = 0;
    s.travel = 0;
    s.origin = 0;
    s.carry = 0;
    s.count = 0;
    s.clock = 0;
    s.motion.position = 0;
    s.motion.velocity = 0;
    s.motion.target = 0;
    put(0, "spring");
  };

  const attach = (target: HTMLElement): (() => void) => {
    element = target;
    target.addEventListener("pointerdown", onDown);
    target.addEventListener("pointermove", onMove);
    target.addEventListener("pointerup", onUp);
    target.addEventListener("pointercancel", onUp);
    target.addEventListener("wheel", onWheel, { passive: false });

    /* Only a fallback, and only ever the element's own width. A ResizeObserver
     * reports a size the engine has already computed — it does not ask for
     * one — so this costs no layout, but a caller that knows its step should
     * hand it over. */
    let sizes: ResizeObserver | null = null;
    if (read().width === undefined && typeof ResizeObserver !== "undefined") {
      sizes = new ResizeObserver((entries) => {
        const entry = entries[0];
        if (entry) observed = entry.contentRect.width;
      });
      sizes.observe(target);
    }

    return () => {
      target.removeEventListener("pointerdown", onDown);
      target.removeEventListener("pointermove", onMove);
      target.removeEventListener("pointerup", onUp);
      target.removeEventListener("pointercancel", onUp);
      target.removeEventListener("wheel", onWheel);
      sizes?.disconnect();
      cancelAnimationFrame(s.frame);
      window.clearTimeout(s.idle);
      s.frame = 0;
      s.idle = 0;
      element = null;
    };
  };

  return {
    attach,
    turn,
    reset,
    busy: () => s.hand !== "none" || s.frame !== 0,
    offset: () => s.motion.position,
  };
}

/**
 * The hook.
 *
 * It builds the engine once and hands it the current options through a ref, so
 * a re-render costs nothing and cannot restart a gesture. The listeners are
 * attached to `surface.current` when the hook mounts, which is after React has
 * set the ref; a surface that is swapped for another element without
 * remounting the hook would need a fresh mount, exactly as the observers
 * elsewhere in this application do.
 */
export function useTurnGesture(options: TurnGestureOptions): TurnGesture {
  const latest = useRef(options);
  latest.current = options;

  const held = useRef<TurnEngine | null>(null);
  const engine = (held.current ??= createTurnEngine(() => latest.current));

  const surface = options.surface;
  useEffect(() => {
    const element = surface.current;
    if (!element) return;
    return engine.attach(element);
  }, [surface, engine]);

  return engine;
}
