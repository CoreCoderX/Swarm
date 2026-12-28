/**
 * Frame-interval measurement helpers for the T0.6 harness. The sampler uses its
 * own requestAnimationFrame loop so intervals reflect the frames the browser is
 * actually willing to deliver while the prototype components render.
 */

export interface FrameStats {
  /** Intervals collected (frames rendered during the measurement window). */
  readonly frames: number;
  readonly durationMs: number;
  readonly fps: number;
  readonly p50Ms: number;
  readonly p95Ms: number;
  readonly p99Ms: number;
  readonly maxMs: number;
  /** Intervals longer than 25 ms (below 40 fps for that frame). */
  readonly over25Ms: number;
  /** Intervals longer than 50 ms (visible jank). */
  readonly over50Ms: number;
}

export interface RenderStats {
  readonly samples: number;
  readonly avgMs: number;
  readonly p95Ms: number;
  readonly maxMs: number;
}

export type ScenarioId =
  "loader-svg" | "loader-canvas" | "loader-clip-path" | "wavy-svg" | "wavy-canvas" | "combined-svg";

export interface ScenarioDefinition {
  readonly id: ScenarioId;
  readonly description: string;
}

export const SCENARIOS: readonly ScenarioDefinition[] = [
  { id: "loader-svg", description: "Indeterminate loader, SVG <path d>" },
  { id: "loader-canvas", description: "Indeterminate loader, Canvas 2D" },
  { id: "loader-clip-path", description: "Indeterminate loader, CSS clip-path: path()" },
  { id: "wavy-svg", description: "Wavy progress, SVG <path d> with clipPath" },
  { id: "wavy-canvas", description: "Wavy progress, Canvas 2D with rect clip" },
  { id: "combined-svg", description: "Loader + wavy progress, both SVG" },
];

export interface ScenarioResult {
  readonly id: ScenarioId;
  readonly description: string;
  readonly frame: FrameStats;
  readonly render: RenderStats;
}

export interface BenchPayload {
  readonly label: string;
  readonly userAgent: string;
  readonly devicePixelRatio: number;
  readonly viewport: { readonly width: number; readonly height: number };
  readonly reducedMotion: boolean;
  readonly startedAt: string;
  readonly settledAfterMs: number;
  readonly warmupMs: number;
  readonly measureMs: number;
  readonly scenarios: readonly ScenarioResult[];
}

export function percentile(sorted: readonly number[], fraction: number): number {
  if (sorted.length === 0) {
    return 0;
  }
  const rank = Math.ceil(fraction * sorted.length) - 1;
  const index = Math.min(Math.max(rank, 0), sorted.length - 1);
  return sorted[index] ?? 0;
}

export function roundTo(value: number, digits: number): number {
  const factor = 10 ** digits;
  return Math.round(value * factor) / factor;
}

/** Computes interval statistics from rAF timestamps (ms). */
export function computeFrameStats(timestamps: readonly number[]): FrameStats {
  const intervals: number[] = [];
  for (let i = 1; i < timestamps.length; i++) {
    const previous = timestamps[i - 1];
    const current = timestamps[i];
    if (previous !== undefined && current !== undefined) {
      intervals.push(current - previous);
    }
  }
  if (intervals.length === 0) {
    return {
      frames: 0,
      durationMs: 0,
      fps: 0,
      p50Ms: 0,
      p95Ms: 0,
      p99Ms: 0,
      maxMs: 0,
      over25Ms: 0,
      over50Ms: 0,
    };
  }
  const sorted = [...intervals].sort((a, b) => a - b);
  const first = timestamps[0] ?? 0;
  const last = timestamps[timestamps.length - 1] ?? first;
  const durationMs = last - first;
  const totalInterval = intervals.reduce((sum, value) => sum + value, 0);
  const fps = durationMs > 0 ? (intervals.length * 1000) / totalInterval : 0;
  let over25Ms = 0;
  let over50Ms = 0;
  for (const interval of intervals) {
    if (interval > 25) {
      over25Ms++;
    }
    if (interval > 50) {
      over50Ms++;
    }
  }
  return {
    frames: intervals.length,
    durationMs: roundTo(durationMs, 1),
    fps: roundTo(fps, 2),
    p50Ms: roundTo(percentile(sorted, 0.5), 2),
    p95Ms: roundTo(percentile(sorted, 0.95), 2),
    p99Ms: roundTo(percentile(sorted, 0.99), 2),
    maxMs: roundTo(sorted[sorted.length - 1] ?? 0, 2),
    over25Ms,
    over50Ms,
  };
}

export function computeRenderStats(samples: readonly number[]): RenderStats {
  if (samples.length === 0) {
    return { samples: 0, avgMs: 0, p95Ms: 0, maxMs: 0 };
  }
  const sorted = [...samples].sort((a, b) => a - b);
  const sum = samples.reduce((total, value) => total + value, 0);
  return {
    samples: samples.length,
    avgMs: roundTo(sum / samples.length, 3),
    p95Ms: roundTo(percentile(sorted, 0.95), 3),
    maxMs: roundTo(sorted[sorted.length - 1] ?? 0, 3),
  };
}

export interface MeasureHooks {
  /** Called with true when the measurement window opens and false when it ends. */
  readonly onCollect?: (collecting: boolean) => void;
}

/**
 * Waits warmupMs, then samples rAF intervals for measureMs. Resolves with the
 * statistics for the measurement window only.
 */
export function measureFrames(
  warmupMs: number,
  measureMs: number,
  hooks: MeasureHooks = {},
): Promise<FrameStats> {
  return new Promise((resolve) => {
    const timestamps: number[] = [];
    let measuring = false;
    let phaseStart = 0;

    const tick = (now: number): void => {
      if (phaseStart === 0) {
        phaseStart = now;
      }
      if (!measuring) {
        if (now - phaseStart >= warmupMs) {
          measuring = true;
          phaseStart = now;
          timestamps.push(now);
          hooks.onCollect?.(true);
        }
        requestAnimationFrame(tick);
        return;
      }
      timestamps.push(now);
      if (now - phaseStart >= measureMs) {
        hooks.onCollect?.(false);
        resolve(computeFrameStats(timestamps));
        return;
      }
      requestAnimationFrame(tick);
    };

    requestAnimationFrame(tick);
  });
}
