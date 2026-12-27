/**
 * Morph animation between two rounded polygons.
 *
 * Port of `Morph.kt` from `androidx.graphics.shapes` 1.1.0 (Apache-2.0, The
 * Android Open Source Project). At construction the outlines are measured,
 * their features mapped, the end polygon is cut and
 * rotated to align with the start, and curves are split so both shapes have the
 * same number of segments. Sampling at progress t linearly interpolates the
 * matched cubic pairs.
 */

import { Cubic } from "./cubic.js";
import { featureMapper } from "./mapping.js";
import { ANGLE_EPSILON, type Bounds, positiveModulo } from "./math.js";
import { LengthMeasurer, MeasuredPolygon, type MeasuredCubic } from "./measure.js";
import type { RoundedPolygon } from "./roundedPolygon.js";

export class Morph {
  private readonly start: RoundedPolygon;
  private readonly end: RoundedPolygon;
  private readonly matches: ReadonlyArray<readonly [Cubic, Cubic]>;

  constructor(start: RoundedPolygon, end: RoundedPolygon) {
    this.start = start;
    this.end = end;
    this.matches = Morph.match(start, end);
  }

  static match(p1: RoundedPolygon, p2: RoundedPolygon): ReadonlyArray<readonly [Cubic, Cubic]> {
    const measurer = new LengthMeasurer();
    const measuredPolygon1 = MeasuredPolygon.measurePolygon(measurer, p1);
    const measuredPolygon2 = MeasuredPolygon.measurePolygon(measurer, p2);

    const doubleMapper = featureMapper(measuredPolygon1.features, measuredPolygon2.features);
    const polygon2CutPoint = doubleMapper.map(0);

    const bs1 = measuredPolygon1;
    const bs2 = measuredPolygon2.cutAndShift(polygon2CutPoint);

    const ret: Array<readonly [Cubic, Cubic]> = [];
    let i1 = 0;
    let i2 = 0;
    let b1: MeasuredCubic | undefined = bs1.get(i1++);
    let b2: MeasuredCubic | undefined = bs2.get(i2++);
    while (b1 !== undefined && b2 !== undefined) {
      const b1a = i1 === bs1.size ? 1 : b1.endOutlineProgress;
      const b2a =
        i2 === bs2.size
          ? 1
          : doubleMapper.mapBack(positiveModulo(b2.endOutlineProgress + polygon2CutPoint, 1));
      const minb = Math.min(b1a, b2a);

      let seg1: MeasuredCubic;
      let newb1: MeasuredCubic | undefined;
      if (b1a > minb + ANGLE_EPSILON) {
        [seg1, newb1] = b1.cutAtProgress(minb);
      } else {
        seg1 = b1;
        newb1 = bs1.get(i1++);
      }

      let seg2: MeasuredCubic;
      let newb2: MeasuredCubic | undefined;
      if (b2a > minb + ANGLE_EPSILON) {
        [seg2, newb2] = b2.cutAtProgress(
          positiveModulo(doubleMapper.map(minb) - polygon2CutPoint, 1),
        );
      } else {
        seg2 = b2;
        newb2 = bs2.get(i2++);
      }

      ret.push([seg1.cubic, seg2.cubic]);
      b1 = newb1;
      b2 = newb2;
    }
    if (b1 !== undefined || b2 !== undefined) {
      throw new Error("Expected both polygons' cubics to be fully matched");
    }
    return ret;
  }

  /**
   * Returns the morphed outline at progress as a closed list of cubics. Values
   * slightly outside [0, 1] are allowed for overshoot effects.
   */
  asCubics(progress: number): Cubic[] {
    const result: Cubic[] = [];
    let firstCubic: Cubic | undefined;
    let lastCubic: Cubic | undefined;
    for (const [startCubic, endCubic] of this.matches) {
      const cubic = new Cubic(0, 0, 0, 0, 0, 0, 0, 0);
      cubic.setInterpolated(startCubic, endCubic, progress);
      if (firstCubic === undefined) {
        firstCubic = cubic;
      }
      if (lastCubic !== undefined) {
        result.push(lastCubic);
      }
      lastCubic = cubic;
    }
    if (lastCubic !== undefined && firstCubic !== undefined) {
      result.push(
        new Cubic(
          lastCubic.anchor0X,
          lastCubic.anchor0Y,
          lastCubic.control0X,
          lastCubic.control0Y,
          lastCubic.control1X,
          lastCubic.control1Y,
          firstCubic.anchor0X,
          firstCubic.anchor0Y,
        ),
      );
    }
    return result;
  }

  /**
   * Allocation-free sampling for renderers: writes each interpolated match into
   * target and invokes callback. Unlike {@link asCubics} it does not emit the
   * closing cubic; renderers close the path themselves.
   */
  forEachCubic(progress: number, target: Cubic, callback: (cubic: Cubic) => void): void {
    for (const [startCubic, endCubic] of this.matches) {
      target.setInterpolated(startCubic, endCubic, progress);
      callback(target);
    }
  }

  get matchCount(): number {
    return this.matches.length;
  }

  calculateBounds(approximate = true): Bounds {
    const startBounds = this.start.calculateBounds(approximate);
    const endBounds = this.end.calculateBounds(approximate);
    return [
      Math.min(startBounds[0], endBounds[0]),
      Math.min(startBounds[1], endBounds[1]),
      Math.max(startBounds[2], endBounds[2]),
      Math.max(startBounds[3], endBounds[3]),
    ];
  }

  calculateMaxBounds(): Bounds {
    const startBounds = this.start.calculateMaxBounds();
    const endBounds = this.end.calculateMaxBounds();
    return [
      Math.min(startBounds[0], endBounds[0]),
      Math.min(startBounds[1], endBounds[1]),
      Math.max(startBounds[2], endBounds[2]),
      Math.max(startBounds[3], endBounds[3]),
    ];
  }
}
