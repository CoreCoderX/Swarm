/**
 * Feature and progress mapping between two shapes.
 *
 * Port of `FeatureMapping.kt` and `FloatMapping.kt` from
 * `androidx.graphics.shapes` 1.1.0 (Apache-2.0, The Android Open Source Project).
 * Corners of start and end shapes are matched
 * by proximity (convex to convex, concave to concave) without crossings, and
 * the resulting pairs define a piecewise-linear, wrapping progress map.
 */

import type { Feature } from "./features.js";
import { DISTANCE_EPSILON, distanceSquared, positiveModulo } from "./math.js";
import type { ProgressableFeature } from "./measure.js";

/** True when progress lies in the wrapping range from progressFrom to progressTo. */
export function progressInRange(
  progress: number,
  progressFrom: number,
  progressTo: number,
): boolean {
  if (progressTo >= progressFrom) {
    return progress >= progressFrom && progress <= progressTo;
  }
  return progress >= progressFrom || progress <= progressTo;
}

export function progressDistance(p1: number, p2: number): number {
  const difference = Math.abs(p1 - p2);
  return Math.min(difference, 1 - difference);
}

/** Maps a value through piecewise-linear segments that wrap around at 1. */
export function linearMap(
  xValues: readonly number[],
  yValues: readonly number[],
  x: number,
): number {
  if (!(x >= 0 && x <= 1)) {
    throw new Error(`Invalid progress: ${x}`);
  }
  let segmentStartIndex = -1;
  for (let i = 0; i < xValues.length; i++) {
    const from = xValues[i];
    const to = xValues[(i + 1) % xValues.length];
    if (from !== undefined && to !== undefined && progressInRange(x, from, to)) {
      segmentStartIndex = i;
      break;
    }
  }
  if (segmentStartIndex < 0) {
    throw new Error(`No mapping segment for progress ${x}`);
  }
  const segmentEndIndex = (segmentStartIndex + 1) % xValues.length;
  const xStart = xValues[segmentStartIndex];
  const xEnd = xValues[segmentEndIndex];
  const yStart = yValues[segmentStartIndex];
  const yEnd = yValues[segmentEndIndex];
  if (xStart === undefined || xEnd === undefined || yStart === undefined || yEnd === undefined) {
    throw new Error("Mapping index out of range");
  }
  const segmentSizeX = positiveModulo(xEnd - xStart, 1);
  const segmentSizeY = positiveModulo(yEnd - yStart, 1);
  const positionInSegment =
    segmentSizeX < 0.001 ? 0.5 : positiveModulo(x - xStart, 1) / segmentSizeX;
  return positiveModulo(yStart + segmentSizeY * positionInSegment, 1);
}

export function validateProgress(progress: readonly number[]): void {
  let prev = progress[progress.length - 1];
  if (prev === undefined) {
    throw new Error("FloatMapping - Progress list is empty");
  }
  let wraps = 0;
  for (const curr of progress) {
    if (!(curr >= 0 && curr < 1)) {
      throw new Error(`FloatMapping - Progress outside of range: ${progress.join(", ")}`);
    }
    if (!(progressDistance(curr, prev) > DISTANCE_EPSILON)) {
      throw new Error(`FloatMapping - Progress repeats a value: ${progress.join(", ")}`);
    }
    if (curr < prev) {
      wraps++;
      if (wraps > 1) {
        throw new Error(`FloatMapping - Progress wraps more than once: ${progress.join(", ")}`);
      }
    }
    prev = curr;
  }
}

/** Two-way piecewise-linear progress mapping built from representative pairs. */
export class DoubleMapper {
  private readonly sourceValues: readonly number[];
  private readonly targetValues: readonly number[];

  constructor(mappings: ReadonlyArray<readonly [number, number]>) {
    this.sourceValues = mappings.map((entry) => entry[0]);
    this.targetValues = mappings.map((entry) => entry[1]);
    validateProgress(this.sourceValues);
    validateProgress(this.targetValues);
  }

  map(x: number): number {
    return linearMap(this.sourceValues, this.targetValues, x);
  }

  mapBack(x: number): number {
    return linearMap(this.targetValues, this.sourceValues, x);
  }
}

const IDENTITY_MAPPING: ReadonlyArray<readonly [number, number]> = [
  [0, 0],
  [0.5, 0.5],
];

export function featureMapper(
  features1: readonly ProgressableFeature[],
  features2: readonly ProgressableFeature[],
): DoubleMapper {
  // Only corners take part in the mapping.
  const corners1 = features1.filter((entry) => entry.feature.isCorner);
  const corners2 = features2.filter((entry) => entry.feature.isCorner);
  const pairs = doMapping(corners1, corners2);
  return new DoubleMapper(pairs);
}

export function featureRepresentativePoint(feature: Feature): { x: number; y: number } {
  const first = feature.cubics[0];
  const last = feature.cubics[feature.cubics.length - 1];
  if (first === undefined || last === undefined) {
    throw new Error("Feature has no cubics");
  }
  return {
    x: (first.anchor0X + last.anchor1X) / 2,
    y: (first.anchor0Y + last.anchor1Y) / 2,
  };
}

export function featureDistSquared(f1: Feature, f2: Feature): number {
  if (f1.isCorner && f2.isCorner && f1.convex !== f2.convex) {
    return Number.MAX_VALUE;
  }
  const p1 = featureRepresentativePoint(f1);
  const p2 = featureRepresentativePoint(f2);
  return distanceSquared(p1.x - p2.x, p1.y - p2.y);
}

/**
 * Greedy matching: consider all corner pairs by increasing distance and accept a
 * pair when neither side is used yet and the mapping stays non-crossing.
 */
export function doMapping(
  features1: readonly ProgressableFeature[],
  features2: readonly ProgressableFeature[],
): Array<[number, number]> {
  const candidates: Array<{ distance: number; f1: ProgressableFeature; f2: ProgressableFeature }> =
    [];
  for (const f1 of features1) {
    for (const f2 of features2) {
      const d = featureDistSquared(f1.feature, f2.feature);
      if (d !== Number.MAX_VALUE) {
        candidates.push({ distance: d, f1, f2 });
      }
    }
  }
  candidates.sort((left, right) => left.distance - right.distance);

  if (candidates.length === 0) {
    return IDENTITY_MAPPING.map(([a, b]) => [a, b]);
  }
  if (candidates.length === 1) {
    const only = candidates[0];
    if (only === undefined) {
      return IDENTITY_MAPPING.map(([a, b]) => [a, b]);
    }
    const f1 = only.f1.progress;
    const f2 = only.f2.progress;
    return [
      [f1, f2],
      [positiveModulo(f1 + 0.5, 1), positiveModulo(f2 + 0.5, 1)],
    ];
  }

  const mapping: Array<[number, number]> = [];
  const usedF1 = new Set<ProgressableFeature>();
  const usedF2 = new Set<ProgressableFeature>();
  for (const candidate of candidates) {
    const { f1, f2 } = candidate;
    if (usedF1.has(f1) || usedF2.has(f2)) {
      continue;
    }
    // Binary search by source progress, rejecting duplicate progress values.
    let lo = 0;
    let hi = mapping.length;
    while (lo < hi) {
      const mid = (lo + hi) >>> 1;
      const entry = mapping[mid];
      if (entry !== undefined && entry[0] < f1.progress) {
        lo = mid + 1;
      } else {
        hi = mid;
      }
    }
    const insertionIndex = lo;
    const existing = mapping[insertionIndex];
    if (existing !== undefined && existing[0] === f1.progress) {
      throw new Error("There can't be two features with the same progress");
    }
    const n = mapping.length;
    if (n >= 1) {
      const before = mapping[(insertionIndex + n - 1) % n];
      const after = mapping[insertionIndex % n];
      if (before === undefined || after === undefined) {
        throw new Error("Mapping index out of range");
      }
      const [before1, before2] = before;
      const [after1, after2] = after;
      // Very close anchors make the DoubleMapper unstable.
      if (
        progressDistance(f1.progress, before1) < DISTANCE_EPSILON ||
        progressDistance(f1.progress, after1) < DISTANCE_EPSILON ||
        progressDistance(f2.progress, before2) < DISTANCE_EPSILON ||
        progressDistance(f2.progress, after2) < DISTANCE_EPSILON
      ) {
        continue;
      }
      if (n > 1 && !progressInRange(f2.progress, before2, after2)) {
        continue;
      }
    }
    mapping.splice(insertionIndex, 0, [f1.progress, f2.progress]);
    usedF1.add(f1);
    usedF2.add(f2);
  }
  return mapping;
}
