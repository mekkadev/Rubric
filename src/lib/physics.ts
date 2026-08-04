/* No DOM, no React, no clock: every function here is of its arguments alone,
 * which is what makes it safe to call from a frame callback.
 *
 * `advance` is the closed-form solution of the damped harmonic oscillator, not
 * a Euler step, and must stay so: it is exact at any step size, so a 50ms frame
 * on a busy machine lands where a run of 8ms frames would have, and it cannot
 * diverge — an explicit step of a spring this stiff does. */

/** A spring, in units of per-second and per-second-squared. `mass` defaults to
 * one, so `stiffness` and `damping` are per unit mass. Same shape as the springs
 * in `spring.ts`, so a curve can be sampled from one of these instead. */
export interface SpringParams {
  stiffness: number;
  damping: number;
  mass?: number;
}

/** Mutated in place: a frame callback that allocates eventually pays for a
 * collection in the middle of a gesture. */
export interface Motion {
  /** Pixels, in whatever coordinate the caller writes its transform in. */
  position: number;
  /** Pixels a second, signed the same way as `position`. */
  velocity: number;
  target: number;
}

/** The page turn. Damping ratio 0.826: one per cent of overshoot, within half
 * a per cent of its travel at 250ms, and inside half a pixel of a full page at
 * about 330ms. */
export const TURN_SPRING: SpringParams = { stiffness: 810, damping: 47 };

/** The first page and the last. Critically damped — from rest it cannot pass
 * its target at all — and tuned to arrive with the turn. */
export const EDGE_SPRING: SpringParams = { stiffness: 850, damping: 58.3 };

/** Apple's rubber band constant: the page follows the hand at 55% and then less
 * and less. */
export const RUBBER = 0.55;

/** Half a pixel: one device pixel on a 2x display. */
const REST_POSITION = 0.5;
/** Pixels a second under which a frame cannot move the page a fifth of a
 * pixel. */
const REST_VELOCITY = 20;
/** A step longer than four frames at 60Hz is a stall, not motion. The
 * integrator survives it, but a page that teleports across a hitch reads as a
 * bug, so time is let go of instead. */
const MAX_STEP = 64;
/** How close to critical damping counts as critical. Either side of one the two
 * roots all but coincide and the general solutions divide by the difference
 * between them; inside this the critical branch is the only well-conditioned
 * one. */
const CRITICAL = 1e-3;

/** With no speed behind it, a release must have carried the page past half of
 * itself. */
const COMMIT = 0.5;
/** Pixels a second that carry a turn whatever the distance. A trackpad flick
 * runs to two thousand and past; a deliberate push rarely passes four hundred. */
const FLICK = 450;
/** Seconds of the release's own speed added to the distance before it is
 * judged. Momentum, not a prediction. */
const PROJECT = 0.14;
/** Under this share of the page there was no gesture, only a touch. */
const SLOP = 0.02;

/** A motion at rest at `position`. */
export function motion(position = 0, velocity = 0, target = position): Motion {
  return { position, velocity, target };
}

/** Point the spring somewhere else, leaving position and velocity alone: an
 * interrupted turn continues at the speed it already had. */
export function retarget(m: Motion, target: number): void {
  m.target = target;
}

/** Step the motion forward by `dtMs` milliseconds. Exact for a constant target
 * across the step, at any step length, in all three damping regimes. */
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

/** Hold the motion inside a hard boundary, stopping it dead on contact. Call
 * after `advance`: a hand still moving inward when it let go can push even a
 * critically damped spring past its target, and at the ends of a book there is
 * nothing past the target to show. */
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
 * slow to leave it again. */
export function atRest(
  m: Motion,
  position = REST_POSITION,
  velocity = REST_VELOCITY,
): boolean {
  return Math.abs(m.position - m.target) <= position && Math.abs(m.velocity) <= velocity;
}

/** How long, in milliseconds, a release of this distance and speed takes to
 * reach the rest `atRest` reports, by running the same integrator. Not for the
 * frame path — it steps the whole motion. */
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

/** A spring that settles in about `ms` at the given damping ratio. `ms` is the
 * envelope figure — inside half a per cent of the starting distance; `settleMs`
 * gives the stricter, pixel-based answer. Ratio 0.82 overshoots about one per
 * cent, 0.7 about five, one not at all. */
export function springFor(ms: number, ratio = 0.82, mass = 1): SpringParams {
  /* Math.max is not a floor when one side is NaN: it answers NaN, and the
   * spring built from it moves the page to NaN, which paints nothing at all.
   * The clamp has to say what it means. */
  const settle = (Number.isFinite(ms) ? Math.max(1, ms) : 1) / 1000;
  const zeta = Number.isFinite(ratio) ? Math.max(ratio, 0.05) : 0.82;
  let w0: number;
  if (zeta < 1) {
    /* Released from rest the envelope is not the distance itself: the phase
     * carried to bring the velocity back to zero makes it 1/sqrt(1 - zeta^2)
     * times it. Sizing the decay against the distance alone is why a spring
     * built from a duration arrives late. */
    const envelope = 1 / Math.sqrt(1 - zeta * zeta);
    w0 = Math.log(envelope / 0.005) / (settle * zeta);
  } else {
    // e^-u (1 + u) = 0.005.
    w0 = 7.43 / settle;
  }
  return { stiffness: w0 * w0 * mass, damping: 2 * zeta * w0 * mass, mass };
}

/**
 * What a released gesture does: carry on, or come back. `offset` and `velocity`
 * are in the caller's own coordinate and so is the answer — 0 is "come home",
 * ±1 is "carry on to ±width".
 *
 * A flick decides on its own in either direction, so flicking back out of a
 * nearly-complete turn returns it; anything slower is judged on distance plus a
 * tenth of a second of momentum.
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

/** The resistance past the first page and the last. `overshoot` is how far the
 * hand has gone past the end, `dimension` the page it is measured against. The
 * result can never exceed one `dimension` however hard it is pulled, and is odd
 * in `overshoot`. */
export function rubberBand(overshoot: number, dimension: number, constant = RUBBER): number {
  if (!(dimension > 0) || overshoot === 0) return 0;
  const pull = Math.abs(overshoot);
  const banded = (1 - 1 / ((pull * constant) / dimension + 1)) * dimension;
  return overshoot < 0 ? -banded : banded;
}

/** `rubberBand` run backwards: the hand position that would show this much
 * band. A gesture beginning while the page springs back from past the end must
 * pick up the hand's travel rather than the pixels on screen, or its first
 * millimetre jumps. */
export function rubberBandInverse(banded: number, dimension: number, constant = RUBBER): number {
  if (!(dimension > 0) || banded === 0) return 0;
  const shown = Math.min(Math.abs(banded), dimension * (1 - 1e-6));
  const pull = (shown * dimension) / (constant * (dimension - shown));
  return banded < 0 ? -pull : pull;
}
