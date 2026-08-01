/* Springs, sampled into CSS `linear()` easings.
 *
 * DESIGN.md permits three animations and specifies each as a spring. Rather
 * than run a physics loop on the main thread for every page turn, we sample
 * the spring once and hand the browser an easing curve it can composite. */

export interface Spring {
  stiffness: number;
  damping: number;
  mass?: number;
}

/** DESIGN.md §7. These are the only springs in the product. */
export const TURN: Spring = { stiffness: 320, damping: 34 };
export const OPEN: Spring = { stiffness: 210, damping: 30 };

/**
 * Sample a spring's normalised position over its settling time and format it
 * as a `linear()` easing function.
 */
export function springEasing(spring: Spring, samples = 40): string {
  const { stiffness, damping, mass = 1 } = spring;
  const duration = springDuration(spring);
  const points: number[] = [];
  for (let i = 0; i <= samples; i++) {
    points.push(springAt((i / samples) * duration, stiffness, damping, mass));
  }
  return `linear(${points.map((p) => p.toFixed(4)).join(",")})`;
}

/** Time in milliseconds for a spring to settle within 0.4% of its target. */
export function springDuration({ stiffness, damping, mass = 1 }: Spring): number {
  const w0 = Math.sqrt(stiffness / mass);
  const zeta = damping / (2 * Math.sqrt(stiffness * mass));
  // Envelope decays as e^(-zeta*w0*t); solve for 0.004.
  const t = zeta < 1 ? -Math.log(0.004) / (zeta * w0) : 5 / w0;
  return Math.round(t * 1000);
}

function springAt(tMs: number, stiffness: number, damping: number, mass: number): number {
  const t = tMs / 1000;
  const w0 = Math.sqrt(stiffness / mass);
  const zeta = damping / (2 * Math.sqrt(stiffness * mass));
  if (zeta < 1) {
    const wd = w0 * Math.sqrt(1 - zeta * zeta);
    return 1 - Math.exp(-zeta * w0 * t) * (Math.cos(wd * t) + ((zeta * w0) / wd) * Math.sin(wd * t));
  }
  return 1 - Math.exp(-w0 * t) * (1 + w0 * t);
}
