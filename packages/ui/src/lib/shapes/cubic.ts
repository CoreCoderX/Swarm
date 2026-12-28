/**
 * Cubic Bezier curve for the shape engine.
 *
 * Port of `Cubic.kt` from `androidx.graphics.shapes` 1.1.0 (Apache-2.0, The
 * Android Open Source Project). A cubic stores two anchors and two control points. Instances are treated as immutable except for
 * {@link Cubic.setInterpolated}, which lets the animation hot path reuse one
 * instance per renderer instead of allocating per frame.
 */

import {
  DISTANCE_EPSILON,
  type Bounds,
  type Point,
  directionVectorXY,
  distance,
  interpolate,
  rotate90,
  sub,
  dot,
} from "./math.js";

export type PointTransformer = (x: number, y: number) => Point;

export class Cubic {
  anchor0X: number;
  anchor0Y: number;
  control0X: number;
  control0Y: number;
  control1X: number;
  control1Y: number;
  anchor1X: number;
  anchor1Y: number;

  constructor(
    anchor0X: number,
    anchor0Y: number,
    control0X: number,
    control0Y: number,
    control1X: number,
    control1Y: number,
    anchor1X: number,
    anchor1Y: number,
  ) {
    this.anchor0X = anchor0X;
    this.anchor0Y = anchor0Y;
    this.control0X = control0X;
    this.control0Y = control0Y;
    this.control1X = control1X;
    this.control1Y = control1Y;
    this.anchor1X = anchor1X;
    this.anchor1Y = anchor1Y;
  }

  /** A straight line represented as a cubic with control points at 1/3 and 2/3. */
  static straightLine(x0: number, y0: number, x1: number, y1: number): Cubic {
    return new Cubic(
      x0,
      y0,
      interpolate(x0, x1, 1 / 3),
      interpolate(y0, y1, 1 / 3),
      interpolate(x0, x1, 2 / 3),
      interpolate(y0, y1, 2 / 3),
      x1,
      y1,
    );
  }

  /** A cubic approximation of the smaller circular arc from (x0, y0) to (x1, y1). */
  static circularArc(
    centerX: number,
    centerY: number,
    x0: number,
    y0: number,
    x1: number,
    y1: number,
  ): Cubic {
    const p0d = directionVectorXY(x0 - centerX, y0 - centerY);
    const p1d = directionVectorXY(x1 - centerX, y1 - centerY);
    const rotatedP0 = rotate90(p0d);
    const rotatedP1 = rotate90(p1d);
    const clockwise = dot(rotatedP0, sub({ x: x1, y: y1 }, { x: centerX, y: centerY })) >= 0;
    const cosa = dot(p0d, p1d);
    if (cosa > 0.999) {
      return Cubic.straightLine(x0, y0, x1, y1);
    }
    const k =
      ((distance(x0 - centerX, y0 - centerY) * 4) / 3) *
      ((Math.sqrt(2 * (1 - cosa)) - Math.sqrt(1 - cosa * cosa)) / (1 - cosa)) *
      (clockwise ? 1 : -1);
    return new Cubic(
      x0,
      y0,
      x0 + rotatedP0.x * k,
      y0 + rotatedP0.y * k,
      x1 - rotatedP1.x * k,
      y1 - rotatedP1.y * k,
      x1,
      y1,
    );
  }

  /** A zero-length cubic at (x, y). */
  static empty(x: number, y: number): Cubic {
    return new Cubic(x, y, x, y, x, y, x, y);
  }

  /** Point at parameter t in [0, 1]. */
  pointOnCurve(t: number): Point {
    const u = 1 - t;
    return {
      x:
        this.anchor0X * (u * u * u) +
        this.control0X * (3 * t * u * u) +
        this.control1X * (3 * t * t * u) +
        this.anchor1X * (t * t * t),
      y:
        this.anchor0Y * (u * u * u) +
        this.control0Y * (3 * t * u * u) +
        this.control1Y * (3 * t * t * u) +
        this.anchor1Y * (t * t * t),
    };
  }

  zeroLength(): boolean {
    return (
      Math.abs(this.anchor0X - this.anchor1X) < DISTANCE_EPSILON &&
      Math.abs(this.anchor0Y - this.anchor1Y) < DISTANCE_EPSILON
    );
  }

  convexTo(next: Cubic): boolean {
    const incomingX = this.anchor1X - this.anchor0X;
    const incomingY = this.anchor1Y - this.anchor0Y;
    const outgoingX = next.anchor1X - this.anchor1X;
    const outgoingY = next.anchor1Y - this.anchor1Y;
    return incomingX * outgoingY - incomingY * outgoingX > 0;
  }

  /** Exact axis-aligned bounds when approximate is false, control-point bounds otherwise. */
  calculateBounds(approximate = false): Bounds {
    if (this.zeroLength()) {
      return [this.anchor0X, this.anchor0Y, this.anchor0X, this.anchor0Y];
    }

    let minX = Math.min(this.anchor0X, this.anchor1X);
    let minY = Math.min(this.anchor0Y, this.anchor1Y);
    let maxX = Math.max(this.anchor0X, this.anchor1X);
    let maxY = Math.max(this.anchor0Y, this.anchor1Y);

    if (approximate) {
      return [
        Math.min(minX, this.control0X, this.control1X),
        Math.min(minY, this.control0Y, this.control1Y),
        Math.max(maxX, this.control0X, this.control1X),
        Math.max(maxY, this.control0Y, this.control1Y),
      ];
    }

    const zeroIsh = (value: number): boolean => Math.abs(value) < DISTANCE_EPSILON;

    const xa = -this.anchor0X + 3 * this.control0X - 3 * this.control1X + this.anchor1X;
    const xb = 2 * this.anchor0X - 4 * this.control0X + 2 * this.control1X;
    const xc = -this.anchor0X + this.control0X;
    const considerX = (t: number): void => {
      if (t >= 0 && t <= 1) {
        const x = this.pointOnCurve(t).x;
        if (x < minX) minX = x;
        if (x > maxX) maxX = x;
      }
    };
    if (zeroIsh(xa)) {
      if (xb !== 0) {
        considerX((2 * xc) / (-2 * xb));
      }
    } else {
      const xs = xb * xb - 4 * xa * xc;
      if (xs >= 0) {
        const root = Math.sqrt(xs);
        considerX((-xb + root) / (2 * xa));
        considerX((-xb - root) / (2 * xa));
      }
    }

    const ya = -this.anchor0Y + 3 * this.control0Y - 3 * this.control1Y + this.anchor1Y;
    const yb = 2 * this.anchor0Y - 4 * this.control0Y + 2 * this.control1Y;
    const yc = -this.anchor0Y + this.control0Y;
    const considerY = (t: number): void => {
      if (t >= 0 && t <= 1) {
        const y = this.pointOnCurve(t).y;
        if (y < minY) minY = y;
        if (y > maxY) maxY = y;
      }
    };
    if (zeroIsh(ya)) {
      if (yb !== 0) {
        considerY((2 * yc) / (-2 * yb));
      }
    } else {
      const ys = yb * yb - 4 * ya * yc;
      if (ys >= 0) {
        const root = Math.sqrt(ys);
        considerY((-yb + root) / (2 * ya));
        considerY((-yb - root) / (2 * ya));
      }
    }

    return [minX, minY, maxX, maxY];
  }

  /** Splits the curve at parameter t, returning the two halves. */
  split(t: number): [Cubic, Cubic] {
    const u = 1 - t;
    const mid = this.pointOnCurve(t);
    const left = new Cubic(
      this.anchor0X,
      this.anchor0Y,
      this.anchor0X * u + this.control0X * t,
      this.anchor0Y * u + this.control0Y * t,
      this.anchor0X * (u * u) + this.control0X * (2 * u * t) + this.control1X * (t * t),
      this.anchor0Y * (u * u) + this.control0Y * (2 * u * t) + this.control1Y * (t * t),
      mid.x,
      mid.y,
    );
    const right = new Cubic(
      mid.x,
      mid.y,
      this.control0X * (u * u) + this.control1X * (2 * u * t) + this.anchor1X * (t * t),
      this.control0Y * (u * u) + this.control1Y * (2 * u * t) + this.anchor1Y * (t * t),
      this.control1X * u + this.anchor1X * t,
      this.control1Y * u + this.anchor1Y * t,
      this.anchor1X,
      this.anchor1Y,
    );
    return [left, right];
  }

  reverse(): Cubic {
    return new Cubic(
      this.anchor1X,
      this.anchor1Y,
      this.control1X,
      this.control1Y,
      this.control0X,
      this.control0Y,
      this.anchor0X,
      this.anchor0Y,
    );
  }

  transformed(f: PointTransformer): Cubic {
    const a0 = f(this.anchor0X, this.anchor0Y);
    const c0 = f(this.control0X, this.control0Y);
    const c1 = f(this.control1X, this.control1Y);
    const a1 = f(this.anchor1X, this.anchor1Y);
    return new Cubic(a0.x, a0.y, c0.x, c0.y, c1.x, c1.y, a1.x, a1.y);
  }

  /** Returns a copy with only the second anchor moved. */
  withAnchor1(x: number, y: number): Cubic {
    return new Cubic(
      this.anchor0X,
      this.anchor0Y,
      this.control0X,
      this.control0Y,
      this.control1X,
      this.control1Y,
      x,
      y,
    );
  }

  /** Linear interpolation between two cubics, written into this instance. */
  setInterpolated(c1: Cubic, c2: Cubic, progress: number): void {
    this.anchor0X = interpolate(c1.anchor0X, c2.anchor0X, progress);
    this.anchor0Y = interpolate(c1.anchor0Y, c2.anchor0Y, progress);
    this.control0X = interpolate(c1.control0X, c2.control0X, progress);
    this.control0Y = interpolate(c1.control0Y, c2.control0Y, progress);
    this.control1X = interpolate(c1.control1X, c2.control1X, progress);
    this.control1Y = interpolate(c1.control1Y, c2.control1Y, progress);
    this.anchor1X = interpolate(c1.anchor1X, c2.anchor1X, progress);
    this.anchor1Y = interpolate(c1.anchor1Y, c2.anchor1Y, progress);
  }
}
