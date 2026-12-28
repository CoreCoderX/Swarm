// Animation schedules for the morphing loading indicator and wavy progress.
//
// Mirrors the Material 3 Expressive indeterminate loading cadence in simplified
// form: one full loop through the seven shapes every 5 s (about 714 ms per
// morph, smoothstep-eased) while the indicator rotates half a turn every
// 4666 ms (the reference GlobalRotationDurationMillis). Wave travel speed is
// expressed in viewBox units per second so every size moves at the same pace.

export const MORPH_COUNT = 7;
export const MORPH_CYCLE_MS = 5000;
export const HALF_TURN_MS = 4666;
export const WAVE_SPEED_PX_PER_S = 48;

export interface LoaderPhase {
  /** Index into the morph sequence for this instant. */
  readonly morphIndex: number;
  /** Eased interpolation in [0, 1] within the current morph. */
  readonly t: number;
  readonly rotationDeg: number;
}

export function smoothstep(t: number): number {
  const clamped = Math.min(Math.max(t, 0), 1);
  return clamped * clamped * (3 - 2 * clamped);
}

function wrap(value: number, period: number): number {
  const wrapped = value % period;
  return wrapped < 0 ? wrapped + period : wrapped;
}

/** Phase of the looping indeterminate loader at `elapsedMs` since mount. */
export function loaderPhase(elapsedMs: number): LoaderPhase {
  const cycleMs = wrap(elapsedMs, MORPH_CYCLE_MS);
  const progress = (cycleMs / MORPH_CYCLE_MS) * MORPH_COUNT;
  const morphIndex = Math.min(Math.floor(progress), MORPH_COUNT - 1);
  const t = smoothstep(progress - morphIndex);
  const turn = wrap((elapsedMs / HALF_TURN_MS) * 180, 360);
  return { morphIndex, t, rotationDeg: turn === 0 ? 0 : -turn };
}

/**
 * Maps determinate progress in [0, 100] onto the morph sequence, returning the
 * morph index and eased interpolation. Progress 0 shows the first shape and
 * progress 100 the final shape with no looping or rotation, so the shape never
 * claims progress the caller did not report.
 */
export function determinatePhase(percent: number, morphCount: number): LoaderPhase {
  const safeCount = Math.max(1, morphCount);
  const clamped = Math.min(Math.max(percent, 0), 100);
  const scaled = (clamped / 100) * safeCount;
  const morphIndex = Math.min(Math.floor(scaled), safeCount - 1);
  return { morphIndex, t: smoothstep(scaled - morphIndex), rotationDeg: 0 };
}
