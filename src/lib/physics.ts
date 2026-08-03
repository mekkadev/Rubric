/* The physics of a page turn: a spring that is integrated, and the two
 * decisions a released gesture needs.
 *
 * There is no React here, no DOM, and no clock. Everything is a function of the
 * numbers it is handed, which is what makes it testable and what makes it safe
 * to call from a frame callback: nothing in this file can read a layout,
 * because nothing in this file knows what a layout is.
 *
 * WHY A SPRING AND NOT AN EASING
 *
 * An easing is a curve sampled against a duration. It has no idea where the
 * page is or how fast it was moving when the reader let go, so a gesture
 * interrupted halfway can only be cancelled and restarted — which is exactly
 * what makes a turn feel like an animation rather than like paper. A spring
 * carries position and velocity. Retarget it mid-flight and the velocity is
 * untouched: the page keeps going the way it was going and simply starts being
 * pulled somewhere else. That single property is most of what "an object with
 * mass" means in a user's hands.
 *
 * The integrator is the closed-form solution of the damped harmonic
 * oscillator, not a Euler step. Two reasons, both practical. It is exact for
 * any step size, so a 50ms frame on a busy machine lands where a run of 8ms
 * frames would have — the turn is the same turn whether or not the compositor
 * kept up. And it cannot explode: a stiff spring stepped explicitly by a long
 * frame diverges, and this one is stiff (680) precisely because the turn is
 * quick.
 *
 * THE TWO SPRINGS
 *
 * TURN_SPRING is a touch underdamped: about one per cent past the target, which
 * on a 700px page is seven pixels of the arriving page sliding a hair too far
 * and coming back. That is what paper does when it lands, and it is the whole
 * difference between a page that stops and a page that settles.
 *
 * EDGE_SPRING is critically damped, because the end of a chapter is a place
 * where overshoot would be a lie: there is nothing past the last page to show.
 * Released from rest it provably cannot cross its target, and `confine` makes
 * that a guarantee rather than a property of the numbers, for the case where
 * the hand was still moving inward when it let go.
 *
 * Both settle in about a quarter of a second: within half a per cent of their
 * travel by 250ms, and inside half a pixel — where the loop stops — by about
 * 320ms for a page-sized travel, 240ms for the short return a rubber band
 * makes. `settleMs` gives that second figure for a given release, which is
 * what a caller wants when it needs to know when a compositor hint can go.
 */

/** A spring, in units of per-second and per-second-squared. `mass` defaults to
 * one, so `stiffness` and `damping` are per unit mass. Deliberately the same
 * shape as the springs in `spring.ts`, so a curve can still be sampled from
 * one of these if a caller wants an easing instead of an integration. */
export interface SpringParams {
  stiffness: number;
  damping: number;
  mass?: number;
}

/** Where something is, how fast it is going, and where it is heading. Mutated
 * in place: a frame callback that allocates is a frame callback that will
 * eventually pay for a collection in the middle of a gesture. */
export interface Motion {
  /** Pixels. Whatever coordinate the caller writes its transform in. */
  position: number;
  /** Pixels a second. Signed the same way as `position`. */
  velocity: number;
  /** Where the spring is pulling. Change it freely; see `retarget`. */
  target: number;
}

/* ---- The springs --------------------------------------------------------- */

/** The page turn. Damping ratio 0.826: one per cent of overshoot, within half
 * a per cent of its travel at 250ms, and inside half a pixel of a full page at
 * about 330ms. */
export const TURN_SPRING: SpringParams = { stiffness: 810, damping: 47 };

/** The first page and the last. Critically damped — from rest it cannot pass
 * its target at all — and tuned to arrive with the turn, so an end of the book
 * is the same material as the middle of it. */
export const EDGE_SPRING: SpringParams = { stiffness: 850, damping: 58.3 };

/** Apple's rubber band constant, and the reason a pull past the end of a book
 * feels like pulling against something rather than like hitting a wall: the
 * page follows the hand at 55% and then less and less. */
export const RUBBER = 0.55;

/* ---- What counts as arrived ---------------------------------------------- */

/** Half a pixel: one device pixel on a 2x display, which is the last place a
 * difference can be seen. */
const REST_POSITION = 0.5;
/** Pixels a second under which a frame cannot move the page a fifth of a
 * pixel. */
const REST_VELOCITY = 20;
/** A step longer than four frames at 60Hz is a stall, not motion. The
 * integrator would survive it — it is exact at any step — but a page that
 * teleports across a hitch reads as a bug, so time is let go of instead. */
const MAX_STEP = 64;
/** How close to critical damping is critical damping. Either side of one the
 * two roots all but coincide, and the general solutions start dividing by the
 * difference between them; inside this the critical branch is both correct to
 * a rounding error and the only one that is well conditioned. */
const CRITICAL = 1e-3;

/* ---- The release decision ------------------------------------------------ */

/** With no speed behind it, a release must have carried the page past half of
 * itself. */
const COMMIT = 0.5;
/** Pixels a second that carry a turn whatever the distance. A trackpad flick
 * runs to two thousand and past; a hand pushing the page across deliberately
 * rarely passes four hundred. */
const FLICK = 450;
/** Seconds of the release's own speed added to the distance before the
 * distance is judged. Short, because this is momentum and not a prediction. */
const PROJECT = 0.14;
/** Under this share of the page there was no gesture, only a touch. */
const SLOP = 0.02;

/* ---- Integration --------------------------------------------------------- */

/** A motion at rest at `position`. */
export function motion(position = 0, velocity = 0, target = position): Motion {
  return { position, velocity, target };
}

/** Point the spring somewhere else. Position and velocity are not touched,
 * which is the whole point: an interrupted turn continues at the speed it
 * already had, and only the destination changes. */
export function retarget(m: Motion, target: number): void {
  m.target = target;
}

/**
 * Step the motion forward by `dtMs` milliseconds of real time.
 *
 * Exact for a constant target across the step, for any step length, in all
 * three damping regimes. No allocation, two transcendental calls, no reads of
 * anything outside the arguments.
 */
export function advance(m: Motion, dtMs: number, spring: SpringParams = TURN_SPRING): void {
  const dt = Math.min(Math.max(dtMs, 0), MAX_STEP) / 1000;
  if (dt === 0) return;

  const mass = spring.mass ?? 1;
  const w0 = Math.sqrt(spring.stiffness / mass);
  const zeta = spring.damping / (2 * Math.sqrt(spring.stiffness * mass));
  if (!Number.isFinite(w0) || w0 <= 0) return;

  // Everything is solved relative to the target, so retargeting is free.
  const x0 = m.position - m.target;
  const v0 = m.velocity;
  const sigma = zeta * w0;
  const decay = Math.exp(-sigma * dt);

  let x: number;
  let v: number;
  if (zeta < 1 - CRITICAL) {
    const wd = w0 * Math.sqrt(1 - zeta * zeta);
    const c = Math.cos(wd * dt);
    const s = Math.sin(wd * dt);
    const b = (v0 + sigma * x0) / wd;
    x = decay * (x0 * c + b * s);
    v = decay * ((-sigma * x0 + b * wd) * c - (sigma * b + x0 * wd) * s);
  } else if (zeta <= 1 + CRITICAL) {
    const b = v0 + w0 * x0;
    x = decay * (x0 + b * dt);
    v = decay * (v0 - w0 * b * dt);
  } else {
    const root = w0 * Math.sqrt(zeta * zeta - 1);
    const r1 = -sigma + root;
    const r2 = -sigma - root;
    const c1 = (v0 - r2 * x0) / (r1 - r2);
    const c2 = x0 - c1;
    const e1 = Math.exp(r1 * dt);
    const e2 = Math.exp(r2 * dt);
    x = c1 * e1 + c2 * e2;
    v = c1 * r1 * e1 + c2 * r2 * e2;
  }

  m.position = m.target + x;
  m.velocity = v;
}

/**
 * Hold the motion inside a hard boundary, and stop it dead on contact.
 *
 * At the first page and the last there is nothing past the target to show, so
 * "does not overshoot" cannot be left to the damping ratio: a hand still moving
 * inward at the moment it let go can push a critically damped spring past its
 * target too. Called after `advance`, this makes the guarantee structural.
 */
export function confine(m: Motion, min: number, max: number): void {
  if (m.position < min) {
    m.position = min;
    if (m.velocity < 0) m.velocity = 0;
  } else if (m.position > max) {
    m.position = max;
    if (m.velocity > 0) m.velocity = 0;
  }
}

/** Whether the motion has arrived: inside half a pixel of its target and too
 * slow to leave it again. The caller snaps to the target and stops. */
export function atRest(
  m: Motion,
  position = REST_POSITION,
  velocity = REST_VELOCITY,
): boolean {
  return Math.abs(m.position - m.target) <= position && Math.abs(m.velocity) <= velocity;
}

/**
 * How long, in milliseconds, a release of this distance and speed takes to come
 * to rest — the same rest `atRest` reports, found by running the same
 * integrator, so it is an answer about this spring rather than about springs.
 *
 * Not for the frame path. It is for a caller that wants to know when a
 * compositor hint can be dropped, and for the tests.
 */
export function settleMs(
  spring: SpringParams,
  distance: number,
  velocity = 0,
  limit = 4000,
): number {
  const m = motion(distance, velocity, 0);
  const step = 4;
  for (let t = step; t <= limit; t += step) {
    advance(m, step, spring);
    if (atRest(m)) return t;
  }
  return limit;
}

/**
 * A spring that settles in about `ms`, with the given damping ratio.
 *
 * Under one the spring overshoots — 0.82 is about a per cent, 0.7 about five —
 * and at one it cannot. The duration is the usual envelope figure: when the
 * motion is inside half a per cent of the distance it started from, which for
 * a page-sized travel is when a reader would call it arrived. `settleMs` gives
 * the stricter, pixel-based answer.
 */
export function springFor(ms: number, ratio = 0.82, mass = 1): SpringParams {
  const settle = Math.max(1, ms) / 1000;
  const zeta = Math.max(ratio, 0.05);
  let w0: number;
  if (zeta < 1) {
    /* Released from rest the envelope is not the distance itself: the phase
     * that has to be carried to bring the velocity back to zero makes it
     * 1/sqrt(1 - zeta^2) times it. Sizing the decay against the distance
     * alone is the reason a spring built from a duration always arrives late,
     * so it is sized against the envelope. */
    const envelope = 1 / Math.sqrt(1 - zeta * zeta);
    w0 = Math.log(envelope / 0.005) / (settle * zeta);
  } else {
    // e^-u (1 + u) = 0.005.
    w0 = 7.43 / settle;
  }
  return { stiffness: w0 * w0 * mass, damping: 2 * zeta * w0 * mass, mass };
}

/* ---- The release --------------------------------------------------------- */

/**
 * What a released gesture does: carry on, or come back.
 *
 * `offset` and `velocity` are in whatever coordinate the caller moves its
 * surface in, and the answer is in the same one — the sign of the offset the
 * release settles at. Zero is "come home"; ±1 is "carry on to ±width". Which
 * page that is, next or previous, is the caller's business and not this
 * function's.
 *
 * Distance alone is the wrong test and so is speed alone. A slow drag that
 * stops just short of halfway is a reader changing their mind, and it returns;
 * a flick that only travelled an inch is a reader turning the page, and it
 * turns. So: a flick decides on its own, in either direction — flicking back
 * out of a turn you have nearly completed returns it — and everything slower
 * is judged on the distance it has plus a tenth of a second of the momentum it
 * is carrying.
 */
export function decide(offset: number, velocity: number, width: number): -1 | 0 | 1 {
  if (!(width > 0)) return 0;
  const side = offset < 0 ? -1 : offset > 0 ? 1 : 0;
  if (side === 0 || Math.abs(offset) < width * SLOP) return 0;

  // Speed along the way the page was pulled.
  const along = velocity * side;
  if (along >= FLICK) return side;
  if (along <= -FLICK) return 0;

  const projected = offset + velocity * PROJECT;
  return projected * side >= width * COMMIT ? side : 0;
}

/* ---- The ends ------------------------------------------------------------ */

/**
 * The resistance past the first page and the last.
 *
 * `overshoot` is how far the hand has gone past the end, `dimension` the size
 * it is being measured against — the page. The page follows at 55% of the hand
 * at first and less and less after, and can never be pulled further than one
 * dimension however hard it is pulled, so there is always somewhere further to
 * go and never anywhere useful. Odd in `overshoot`: pulling the other way gives
 * the same curve mirrored.
 */
export function rubberBand(overshoot: number, dimension: number, constant = RUBBER): number {
  if (!(dimension > 0) || overshoot === 0) return 0;
  const pull = Math.abs(overshoot);
  const banded = (1 - 1 / ((pull * constant) / dimension + 1)) * dimension;
  return overshoot < 0 ? -banded : banded;
}

/**
 * The hand position that would show this much band — `rubberBand` run
 * backwards.
 *
 * A new gesture that begins while the page is springing back from past the end
 * has to pick up the hand's travel, not the pixels on screen, or the first
 * millimetre of the new gesture jumps. This is how it picks it up.
 */
export function rubberBandInverse(banded: number, dimension: number, constant = RUBBER): number {
  if (!(dimension > 0) || banded === 0) return 0;
  const shown = Math.min(Math.abs(banded), dimension * (1 - 1e-6));
  const pull = (shown * dimension) / (constant * (dimension - shown));
  return banded < 0 ? -pull : pull;
}
