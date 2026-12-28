/**
 * Spring curves for Material 3 Expressive motion tokens.
 *
 * Material 3 Expressive motion schemes are defined as damped springs (damping
 * ratio, stiffness) rather than fixed durations. For CSS transitions the
 * generator samples each spring once and emits a `linear()` easing plus a
 * settle duration; `springPosition` stays the single source of truth for both
 * the generator and tests.
 */

/** A mass-1 damped spring ending at 1 with initial velocity 0. */
export interface SpringSpec {
  /** Damping ratio: 1 is critically damped, below 1 overshoots. */
  readonly dampingRatio: number;
  /** Spring stiffness in 1/s^2 scaled units (Material `stiffness` token). */
  readonly stiffness: number;
}

/** Sampled spring ready for CSS and documentation. */
export interface SpringCurve {
  /** Time until the curve stays within 0.1% of the target. */
  readonly durationMs: number;
  /** CSS `linear()` easing string, starting at 0 and ending at 1. */
  readonly easing: string;
  /** Normalized curve samples at evenly spaced times from 0 to `durationMs`. */
  readonly samples: readonly number[];
}

/** Default Material 3 Expressive spring tokens (from `ExpressiveMotionTokens.kt`). */
export const SPRING_SPECS = {
  spatialFast: { dampingRatio: 0.6, stiffness: 800 },
  spatialDefault: { dampingRatio: 0.8, stiffness: 380 },
  spatialSlow: { dampingRatio: 0.8, stiffness: 200 },
  effectsFast: { dampingRatio: 1, stiffness: 3800 },
  effectsDefault: { dampingRatio: 1, stiffness: 1600 },
  effectsSlow: { dampingRatio: 1, stiffness: 800 },
} as const satisfies Record<string, SpringSpec>;

/** Names of the Material 3 Expressive spring tokens. */
export type SpringName = keyof typeof SPRING_SPECS;

const SETTLE_EPSILON = 0.001;
const SETTLE_MARGIN = 1.02;

function naturalFrequency(spec: SpringSpec): number {
  return Math.sqrt(spec.stiffness);
}

/**
 * Position of the spring at `timeMs` after leaving 0 toward 1.
 *
 * Underdamped springs use the textbook second-order step response; critically
 * damped (and overdamped) springs use the non-oscillating solution.
 */
export function springPosition(spec: SpringSpec, timeMs: number): number {
  const t = Math.max(0, timeMs) / 1000;
  const omega = naturalFrequency(spec);
  const zeta = spec.dampingRatio;
  if (zeta < 1) {
    const omegaD = omega * Math.sqrt(1 - zeta * zeta);
    const decay = Math.exp(-zeta * omega * t);
    const angle = omegaD * t;
    return 1 - decay * (Math.cos(angle) + ((zeta * omega) / omegaD) * Math.sin(angle));
  }
  const decay = Math.exp(-omega * t);
  return 1 - decay * (1 + omega * t);
}

/**
 * Computes how long the spring needs to settle within `epsilon` of 1.
 *
 * The underdamped envelope `exp(-zeta * omega * t) / sqrt(1 - zeta^2)` bounds
 * the error from above. For the critically damped `zeta >= 1` case the monotone
 * error `exp(-omega * t) * (1 + omega * t)` is solved by fixed-point iteration.
 */
export function springSettleMs(spec: SpringSpec, epsilon = SETTLE_EPSILON): number {
  const omega = naturalFrequency(spec);
  const zeta = spec.dampingRatio;
  let seconds: number;
  if (zeta < 1) {
    const amplitude = 1 / Math.sqrt(1 - zeta * zeta);
    seconds = Math.log(amplitude / epsilon) / (zeta * omega);
  } else {
    let estimate = Math.log(1 / epsilon) / omega;
    for (let i = 0; i < 8; i++) {
      estimate = (Math.log(1 / epsilon) + Math.log(1 + omega * estimate)) / omega;
    }
    seconds = estimate;
  }
  return Math.ceil(seconds * SETTLE_MARGIN * 1000);
}

function formatNumber(value: number, digits: number): string {
  const rounded = Number(value.toFixed(digits));
  return String(rounded === 0 ? 0 : rounded);
}

/**
 * Samples a spring into a CSS `linear()` easing and duration.
 *
 * Samples include `0` at 0% and exactly `1` at 100%. In between, slightly
 * overshooting values (for underdamped springs) are kept so CSS reproduces the
 * expressive bounce.
 */
export function springCurve(spec: SpringSpec, sampleCount = 48): SpringCurve {
  const durationMs = springSettleMs(spec);
  const samples: number[] = [];
  const points: string[] = [];
  for (let i = 0; i <= sampleCount; i++) {
    const t = (i / sampleCount) * durationMs;
    // The curve is defined to end at the target; the settle epsilon is < 0.1%.
    const value = i === sampleCount ? 1 : springPosition(spec, t);
    samples.push(value);
    if (i === 0) {
      points.push("0");
    } else if (i === sampleCount) {
      points.push("1");
    } else {
      const percent = formatNumber((i / sampleCount) * 100, 2);
      points.push(`${formatNumber(value, 4)} ${percent}%`);
    }
  }
  return { durationMs, easing: `linear(${points.join(", ")})`, samples };
}
