import { describe, expect, it } from "vitest";

import {
  advance,
  atRest,
  confine,
  decide,
  EDGE_SPRING,
  motion,
  retarget,
  rubberBand,
  rubberBandInverse,
  settleMs,
  springFor,
  TURN_SPRING,
  type SpringParams,
} from "./physics";

/** Run a motion to `ms` in steps of `step`, so two different step sizes can be
 * compared against each other. */
function run(spring: SpringParams, ms: number, step: number, from = 100, velocity = 0) {
  const m = motion(from, velocity, 0);
  for (let t = 0; t < ms; t += step) advance(m, Math.min(step, ms - t), spring);
  return m;
}

describe("advance", () => {
  // The comment on the module says this is a closed form and exact at any step
  // size. That is the whole reason a stalled frame does not throw the page
  // somewhere else, so it is worth holding to.
  it("lands in the same place however the time is cut up", () => {
    const coarse = run(TURN_SPRING, 120, 40);
    const fine = run(TURN_SPRING, 120, 1);
    expect(coarse.position).toBeCloseTo(fine.position, 6);
    expect(coarse.velocity).toBeCloseTo(fine.velocity, 4);
  });

  it("is exact for the critically damped spring too", () => {
    const coarse = run(EDGE_SPRING, 100, 50);
    const fine = run(EDGE_SPRING, 100, 2);
    expect(coarse.position).toBeCloseTo(fine.position, 6);
  });

  // The general solution divides by the difference between two roots that
  // coincide at critical damping; near there it has to take the other branch or
  // it divides by nearly nothing.
  it("stays finite either side of critical damping", () => {
    for (const damping of [56.5, 56.56, 56.568, 56.5685, 56.57, 56.6]) {
      const m = run({ stiffness: 800, damping }, 200, 16);
      expect(Number.isFinite(m.position)).toBe(true);
      expect(Number.isFinite(m.velocity)).toBe(true);
      expect(Math.abs(m.position)).toBeLessThan(100);
    }
  });

  it("cannot be thrown by a stalled frame", () => {
    const stalled = run(TURN_SPRING, 400, 400);
    const steady = run(TURN_SPRING, 400, 16);
    // A step longer than four frames is let go of rather than integrated, so
    // the two do not agree — but the long one must still be somewhere sane.
    expect(Math.abs(stalled.position)).toBeLessThanOrEqual(100);
    expect(Number.isFinite(stalled.velocity)).toBe(true);
    expect(Math.abs(steady.position)).toBeLessThan(1);
  });

  it("does nothing for a step of zero or less", () => {
    const m = motion(50, 10, 0);
    advance(m, 0, TURN_SPRING);
    expect(m.position).toBe(50);
    advance(m, -16, TURN_SPRING);
    expect(m.position).toBe(50);
  });

  it("settles at the target rather than short of it", () => {
    const m = motion(300, 0, 0);
    for (let t = 0; t < 2000; t += 8) advance(m, 8, TURN_SPRING);
    expect(m.position).toBeCloseTo(0, 3);
    expect(m.velocity).toBeCloseTo(0, 3);
  });
});

describe("the turn spring", () => {
  it("overshoots about one per cent, as its comment claims", () => {
    const m = motion(1000, 0, 0);
    let furthest = 0;
    for (let t = 0; t < 1000; t += 2) {
      advance(m, 2, TURN_SPRING);
      if (m.position < furthest) furthest = m.position;
    }
    const overshoot = Math.abs(furthest) / 1000;
    expect(overshoot).toBeGreaterThan(0.002);
    expect(overshoot).toBeLessThan(0.02);
  });

  it("is within half a pixel of a full page by about a third of a second", () => {
    expect(settleMs(TURN_SPRING, 1000)).toBeLessThanOrEqual(360);
  });

  it("never passes its target from rest at the edges", () => {
    const m = motion(400, 0, 0);
    for (let t = 0; t < 1000; t += 2) {
      advance(m, 2, EDGE_SPRING);
      expect(m.position).toBeGreaterThanOrEqual(-0.001);
    }
  });
});

describe("springFor", () => {
  it("settles near the duration it was asked for", () => {
    for (const asked of [200, 340, 600]) {
      const settled = settleMs(springFor(asked), 1000);
      expect(settled).toBeGreaterThan(asked * 0.5);
      expect(settled).toBeLessThan(asked * 1.6);
    }
  });

  it("gives a critically damped spring at ratio one", () => {
    const { stiffness, damping, mass } = springFor(300, 1);
    expect(damping / (2 * Math.sqrt(stiffness * (mass ?? 1)))).toBeCloseTo(1, 6);
  });

  it("refuses to divide by zero on a nonsense duration", () => {
    for (const ms of [0, -1, Number.NaN]) {
      const spring = springFor(ms);
      expect(Number.isFinite(spring.stiffness)).toBe(true);
      expect(Number.isFinite(spring.damping)).toBe(true);
    }
  });
});

describe("decide", () => {
  const width = 800;

  it("comes home from a small pull", () => {
    expect(decide(20, 0, width)).toBe(0);
    expect(decide(-20, 0, width)).toBe(0);
  });

  it("carries on past half a page", () => {
    expect(decide(500, 0, width)).toBe(1);
    expect(decide(-500, 0, width)).toBe(-1);
  });

  it("lets a flick decide on its own", () => {
    expect(decide(120, 1500, width)).toBe(1);
    expect(decide(-120, -1500, width)).toBe(-1);
  });

  it("returns a nearly complete turn that is flicked back", () => {
    expect(decide(700, -1500, width)).toBe(0);
  });

  it("answers nothing for a width it cannot measure against", () => {
    expect(decide(500, 2000, 0)).toBe(0);
    expect(decide(500, 2000, -10)).toBe(0);
  });

  it("is symmetric", () => {
    for (const offset of [50, 200, 420, 700]) {
      for (const velocity of [-1800, -300, 0, 300, 1800]) {
        // `+ 0` because negating a zero answer gives -0, and the two are the
        // same decision.
        expect(decide(-offset, -velocity, width) + 0).toBe(-decide(offset, velocity, width) + 0);
      }
    }
  });
});

describe("rubberBand", () => {
  it("is odd in the overshoot", () => {
    expect(rubberBand(-300, 800)).toBeCloseTo(-rubberBand(300, 800), 10);
  });

  it("never shows more than one page however hard it is pulled", () => {
    for (const pull of [100, 1_000, 100_000, 1e9]) {
      expect(Math.abs(rubberBand(pull, 800))).toBeLessThan(800);
    }
  });

  it("resists more the further it goes", () => {
    const first = rubberBand(100, 800);
    const second = rubberBand(200, 800) - first;
    expect(second).toBeLessThan(first);
  });

  it("round-trips through its inverse", () => {
    for (const pull of [1, 40, 250, 900, 5000]) {
      expect(rubberBandInverse(rubberBand(pull, 800), 800)).toBeCloseTo(pull, 4);
      expect(rubberBandInverse(rubberBand(-pull, 800), 800)).toBeCloseTo(-pull, 4);
    }
  });

  it("answers zero for a dimension it cannot measure against", () => {
    expect(rubberBand(100, 0)).toBe(0);
    expect(rubberBandInverse(100, 0)).toBe(0);
  });
});

describe("confine and retarget", () => {
  it("stops a motion dead at the boundary it is pushed past", () => {
    const m = motion(-50, -900, -50);
    confine(m, 0, 100);
    expect(m.position).toBeGreaterThanOrEqual(0);
    expect(m.position).toBeLessThanOrEqual(100);
  });

  it("keeps the speed when the target moves under it", () => {
    const m = motion(10, 500, 0);
    retarget(m, 800);
    expect(m.target).toBe(800);
    expect(m.velocity).toBe(500);
    expect(m.position).toBe(10);
  });
});

describe("atRest", () => {
  it("is false while there is still speed", () => {
    expect(atRest(motion(0, 400, 0))).toBe(false);
  });

  it("is false while there is still distance", () => {
    expect(atRest(motion(40, 0, 0))).toBe(false);
  });

  it("is true within half a pixel and a crawl", () => {
    expect(atRest(motion(0.2, 5, 0))).toBe(true);
  });
});
