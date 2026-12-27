/**
 * Outline measurement used by the morph engine.
 *
 * Port of `PolygonMeasure.kt` from `androidx.graphics.shapes` 1.1.0 (Apache-2.0,
 * The Android Open Source Project). Each cubic gets a progress range along the
 * outline (based on arc length approximated by
 * three chords) so that two shapes can be cut and matched at matching progress.
 */

import type { Cubic } from "./cubic.js";
import type { Feature } from "./features.js";
import { DISTANCE_EPSILON, distance, positiveModulo } from "./math.js";
import type { RoundedPolygon } from "./roundedPolygon.js";

/** A feature paired with its outline progress. */
export interface ProgressableFeature {
  readonly progress: number;
  readonly feature: Feature;
}

/** Measures cubics in an abstract unit; the morph engine uses arc length. */
export interface Measurer {
  measureCubic(cubic: Cubic): number;
  findCubicCutPoint(cubic: Cubic, measure: number): number;
}

/** A measured cubic with its outline progress range and a reference to its polygon measurer. */
export class MeasuredCubic {
  readonly cubic: Cubic;
  readonly measuredSize: number;
  startOutlineProgress: number;
  endOutlineProgress: number;
  private readonly measurer: Measurer;

  constructor(
    measurer: Measurer,
    cubic: Cubic,
    startOutlineProgress: number,
    endOutlineProgress: number,
  ) {
    if (endOutlineProgress < startOutlineProgress) {
      throw new Error(
        "endOutlineProgress is expected to be equal or greater than startOutlineProgress",
      );
    }
    this.measurer = measurer;
    this.cubic = cubic;
    this.measuredSize = measurer.measureCubic(cubic);
    this.startOutlineProgress = startOutlineProgress;
    this.endOutlineProgress = endOutlineProgress;
  }

  updateProgressRange(start?: number, end?: number): void {
    const nextStart = start ?? this.startOutlineProgress;
    const nextEnd = end ?? this.endOutlineProgress;
    if (nextEnd < nextStart) {
      throw new Error(
        "endOutlineProgress is expected to be equal or greater than startOutlineProgress",
      );
    }
    this.startOutlineProgress = nextStart;
    this.endOutlineProgress = nextEnd;
  }

  /** Cuts this measured cubic at an outline progress value, returning both halves. */
  cutAtProgress(cutOutlineProgress: number): [MeasuredCubic, MeasuredCubic] {
    const boundedCut = Math.min(
      Math.max(cutOutlineProgress, this.startOutlineProgress),
      this.endOutlineProgress,
    );
    const outlineProgressSize = this.endOutlineProgress - this.startOutlineProgress;
    const progressFromStart = boundedCut - this.startOutlineProgress;
    const relativeProgress = progressFromStart / outlineProgressSize;
    const t = this.measurer.findCubicCutPoint(this.cubic, relativeProgress * this.measuredSize);
    if (!(t >= 0 && t <= 1)) {
      throw new Error("Cubic cut point is expected to be between 0 and 1");
    }
    const [c1, c2] = this.cubic.split(t);
    return [
      new MeasuredCubic(this.measurer, c1, this.startOutlineProgress, boundedCut),
      new MeasuredCubic(this.measurer, c2, boundedCut, this.endOutlineProgress),
    ];
  }
}

export class MeasuredPolygon {
  readonly measurer: Measurer;
  readonly features: readonly ProgressableFeature[];
  readonly cubics: readonly MeasuredCubic[];

  private constructor(
    measurer: Measurer,
    features: readonly ProgressableFeature[],
    cubics: readonly Cubic[],
    outlineProgress: readonly number[],
  ) {
    if (outlineProgress.length !== cubics.length + 1) {
      throw new Error("Outline progress size is expected to be the cubics size + 1");
    }
    if (outlineProgress[0] !== 0) {
      throw new Error("First outline progress value is expected to be zero");
    }
    if (outlineProgress[outlineProgress.length - 1] !== 1) {
      throw new Error("Last outline progress value is expected to be one");
    }
    this.measurer = measurer;
    this.features = features;
    const measuredCubics: MeasuredCubic[] = [];
    let startOutlineProgress = 0;
    for (let index = 0; index < cubics.length; index++) {
      const cubic = cubics[index];
      const endProgress = outlineProgress[index + 1];
      const startProgress = outlineProgress[index];
      if (cubic === undefined || endProgress === undefined || startProgress === undefined) {
        throw new Error("Outline progress index out of range");
      }
      // Drop empty cubics (zero outline progress); the next cubic inherits the start.
      if (endProgress - startProgress > DISTANCE_EPSILON) {
        measuredCubics.push(new MeasuredCubic(measurer, cubic, startOutlineProgress, endProgress));
        startOutlineProgress = endProgress;
      }
    }
    const last = measuredCubics[measuredCubics.length - 1];
    if (last === undefined) {
      throw new Error("Measured polygon has no cubics");
    }
    last.updateProgressRange(undefined, 1);
    this.cubics = measuredCubics;
  }

  get size(): number {
    return this.cubics.length;
  }

  get(index: number): MeasuredCubic | undefined {
    return this.cubics[index];
  }

  /** Cuts the outline at cuttingPoint and rotates the list so that point becomes progress 0. */
  cutAndShift(cuttingPoint: number): MeasuredPolygon {
    if (!(cuttingPoint >= 0 && cuttingPoint <= 1)) {
      throw new Error("Cutting point is expected to be between 0 and 1");
    }
    if (cuttingPoint < DISTANCE_EPSILON) {
      return this;
    }
    const targetIndex = this.cubics.findIndex(
      (cubic) =>
        cuttingPoint >= cubic.startOutlineProgress && cuttingPoint <= cubic.endOutlineProgress,
    );
    const target = this.cubics[targetIndex];
    if (target === undefined) {
      throw new Error("Cutting point does not fall on any measured cubic");
    }
    const [b1, b2] = target.cutAtProgress(cuttingPoint);

    const retCubics: Cubic[] = [b2.cubic];
    for (let i = 1; i < this.cubics.length; i++) {
      const cubic = this.cubics[(i + targetIndex) % this.cubics.length];
      if (cubic === undefined) {
        throw new Error("Measured cubic index out of range");
      }
      retCubics.push(cubic.cubic);
    }
    retCubics.push(b1.cubic);

    const retOutlineProgress: number[] = [];
    for (let index = 0; index < this.cubics.length + 2; index++) {
      if (index === 0) {
        retOutlineProgress.push(0);
      } else if (index === this.cubics.length + 1) {
        retOutlineProgress.push(1);
      } else {
        const cubicIndex = (targetIndex + index - 1) % this.cubics.length;
        const cubic = this.cubics[cubicIndex];
        if (cubic === undefined) {
          throw new Error("Measured cubic index out of range");
        }
        retOutlineProgress.push(positiveModulo(cubic.endOutlineProgress - cuttingPoint, 1));
      }
    }

    const newFeatures: ProgressableFeature[] = this.features.map((entry) => ({
      progress: positiveModulo(entry.progress - cuttingPoint, 1),
      feature: entry.feature,
    }));

    return new MeasuredPolygon(this.measurer, newFeatures, retCubics, retOutlineProgress);
  }

  static measurePolygon(measurer: Measurer, polygon: RoundedPolygon): MeasuredPolygon {
    const cubics: Cubic[] = [];
    const featureToCubic: Array<{ feature: Feature; cubicIndex: number }> = [];
    for (const feature of polygon.features) {
      for (let cubicIndex = 0; cubicIndex < feature.cubics.length; cubicIndex++) {
        const cubic = feature.cubics[cubicIndex];
        if (cubic === undefined) {
          throw new Error("Feature cubic index out of range");
        }
        if (feature.isCorner && cubicIndex === Math.floor(feature.cubics.length / 2)) {
          featureToCubic.push({ feature, cubicIndex: cubics.length });
        }
        cubics.push(cubic);
      }
    }

    const measures: number[] = [0];
    let cumulative = 0;
    for (const cubic of cubics) {
      const measured = measurer.measureCubic(cubic);
      if (!(measured >= 0)) {
        throw new Error("Measured cubic is expected to be greater or equal to zero");
      }
      cumulative += measured;
      measures.push(cumulative);
    }
    const totalMeasure = measures[measures.length - 1] ?? 0;
    const outlineProgress = measures.map((measure) => measure / totalMeasure);

    const features: ProgressableFeature[] = [];
    for (const entry of featureToCubic) {
      const start = outlineProgress[entry.cubicIndex];
      const end = outlineProgress[entry.cubicIndex + 1];
      if (start === undefined || end === undefined) {
        throw new Error("Outline progress index out of range");
      }
      features.push({
        progress: positiveModulo((start + end) / 2, 1),
        feature: entry.feature,
      });
    }

    return new MeasuredPolygon(measurer, features, cubics, outlineProgress);
  }
}

/**
 * Approximates cubic arc length with three chords. The reference library
 * documents at least 98.5% accuracy on circular arcs with this setting.
 */
export class LengthMeasurer implements Measurer {
  private readonly segments = 3;

  measureCubic(cubic: Cubic): number {
    return this.closestProgressTo(cubic, Number.POSITIVE_INFINITY)[1];
  }

  findCubicCutPoint(cubic: Cubic, measure: number): number {
    return this.closestProgressTo(cubic, measure)[0];
  }

  private closestProgressTo(cubic: Cubic, threshold: number): [number, number] {
    let total = 0;
    let remainder = threshold;
    let prev = { x: cubic.anchor0X, y: cubic.anchor0Y };
    for (let i = 1; i <= this.segments; i++) {
      const progress = i / this.segments;
      const point = cubic.pointOnCurve(progress);
      const segment = distance(point.x - prev.x, point.y - prev.y);
      if (segment >= remainder) {
        return [progress - (1 - remainder / segment) / this.segments, threshold];
      }
      remainder -= segment;
      total += segment;
      prev = point;
    }
    return [1, total];
  }
}
