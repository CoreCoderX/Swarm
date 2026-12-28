// Adaptive frame pacing for JS-driven SVG animation.
//
// Measures recent requestAnimationFrame deltas with a fixed-size ring buffer
// (no per-frame allocations) and drops rendering to 30 fps when the average
// frame time exceeds a slow threshold, recovering to 60 fps once frames are
// fast again. Components skip draws on skipped frames, trading smoothness for
// predictable CPU load on low-end devices (T0.6 fallback requirement).

export const FULL_FPS = 60;
export const FALLBACK_FPS = 30;
/** Average frame time above which rendering drops to 30 fps. */
export const SLOW_FRAME_THRESHOLD_MS = 21;
/** Average frame time below which rendering recovers to 60 fps. */
export const RECOVERY_FRAME_THRESHOLD_MS = 15;
/** Frames required before a mode switch is considered. */
export const MIN_SAMPLES = 6;
const SAMPLE_WINDOW = 24;
/** Tolerance so a steady 60 Hz rAF cadence (~16.6 ms) is not half-rate. */
const INTERVAL_TOLERANCE_MS = 1;

export class FramePacer {
  readonly #samples: Float64Array;
  #cursor = 0;
  #count = 0;
  #fps: typeof FULL_FPS | typeof FALLBACK_FPS = FULL_FPS;
  #lastRenderMs = Number.NEGATIVE_INFINITY;

  constructor(windowSize: number = SAMPLE_WINDOW) {
    this.#samples = new Float64Array(Math.max(MIN_SAMPLES, windowSize));
  }

  get fps(): typeof FULL_FPS | typeof FALLBACK_FPS {
    return this.#fps;
  }

  get throttled(): boolean {
    return this.#fps === FALLBACK_FPS;
  }

  /** Feeds one measured frame delta (ms between rAF callbacks). */
  observeFrame(deltaMs: number): void {
    if (!Number.isFinite(deltaMs) || deltaMs <= 0) {
      return;
    }
    this.#samples[this.#cursor] = deltaMs;
    this.#cursor = (this.#cursor + 1) % this.#samples.length;
    if (this.#count < this.#samples.length) {
      this.#count++;
    }
    if (this.#count < MIN_SAMPLES) {
      return;
    }
    let sum = 0;
    for (let i = 0; i < this.#count; i++) {
      sum += this.#samples[i] ?? 0;
    }
    const average = sum / this.#count;
    if (this.#fps === FULL_FPS && average > SLOW_FRAME_THRESHOLD_MS) {
      this.#fps = FALLBACK_FPS;
    } else if (this.#fps === FALLBACK_FPS && average < RECOVERY_FRAME_THRESHOLD_MS) {
      this.#fps = FULL_FPS;
    }
  }

  /**
   * Returns true when `nowMs` is due for a draw at the active frame rate and
   * records `nowMs` as the last rendered timestamp.
   */
  shouldRender(nowMs: number): boolean {
    const interval = 1000 / this.#fps - INTERVAL_TOLERANCE_MS;
    if (nowMs - this.#lastRenderMs < interval) {
      return false;
    }
    this.#lastRenderMs = nowMs;
    return true;
  }

  /** Clears measurements and pacing state (used when a component restarts). */
  reset(): void {
    this.#samples.fill(0);
    this.#cursor = 0;
    this.#count = 0;
    this.#fps = FULL_FPS;
    this.#lastRenderMs = Number.NEGATIVE_INFINITY;
  }
}
