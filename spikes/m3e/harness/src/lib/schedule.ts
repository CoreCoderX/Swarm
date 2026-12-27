/**
 * Animation schedule for the T0.6 prototypes.
 *
 * Mirrors the Material 3 Expressive indeterminate loading indicator cadence in
 * simplified form: one full loop through the seven shapes every 5 s (about
 * 714 ms per morph, smoothstep-eased) while the indicator rotates half a turn
 * every 4666 ms (the reference GlobalRotationDurationMillis), matching the
 * reference's morph-then-rotate feel closely enough to exercise the engine.
 */

export const MORPH_COUNT = 7;
export const MORPH_CYCLE_MS = 5000;
export const HALF_TURN_MS = 4666;
export const WAVE_SPEED_PX_PER_S = 48;

export interface LoaderPhase {
  readonly morphIndex: number;
  readonly t: number;
  readonly rotationDeg: number;
}

export function smoothstep(t: number): number {
  const clamped = Math.min(Math.max(t, 0), 1);
  return clamped * clamped * (3 - 2 * clamped);
}

export function loaderPhase(elapsedMs: number): LoaderPhase {
  const cycleMs = elapseIntoCycle(elapsedMs, MORPH_CYCLE_MS);
  const progress = (cycleMs / MORPH_CYCLE_MS) * MORPH_COUNT;
  const morphIndex = Math.min(Math.floor(progress), MORPH_COUNT - 1);
  const t = smoothstep(progress - morphIndex);
  const rotationDeg = -((elapsedMs / HALF_TURN_MS) * 180) % 360;
  return { morphIndex, t, rotationDeg };
}

function elapseIntoCycle(elapsedMs: number, cycleMs: number): number {
  const wrapped = elapsedMs % cycleMs;
  return wrapped < 0 ? wrapped + cycleMs : wrapped;
}
