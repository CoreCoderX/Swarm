/**
 * Rounded polygons made of cubic Bezier curves.
 *
 * Port of `RoundedPolygon.kt`, `CornerRounding.kt` and `Shapes.kt` from
 * `androidx.graphics.shapes` 1.1.0 (Apache-2.0, The Android Open Source Project).
 * Supports the constructors and helpers the
 * Material 3 Expressive shape library needs: vertex lists with per-vertex
 * rounding, feature lists, circle, rectangle, star and pill. `pillStar` and
 * SVG path parsing are intentionally out of scope for the T0.6 spike.
 */

import { Cubic, type PointTransformer } from "./cubic.js";
import { Feature } from "./features.js";
import {
  DISTANCE_EPSILON,
  ZERO,
  type Bounds,
  type Point,
  add,
  distance,
  distanceSquared,
  directionVectorXY,
  divide,
  dot,
  interpolate,
  radialToCartesian,
  rotate90,
  scale,
  square,
  sub,
} from "./math.js";

/** Amount and quality of rounding applied at a polygon vertex. */
export interface CornerRounding {
  readonly radius: number;
  readonly smoothing: number;
}

export const UNROUNDED: CornerRounding = { radius: 0, smoothing: 0 };

export function cornerRounding(radius = 0, smoothing = 0): CornerRounding {
  return { radius, smoothing };
}

interface RoundedCornerPoint {
  readonly x: number;
  readonly y: number;
}

function interpolatePoint(start: Point, stop: Point, fraction: number): Point {
  return {
    x: interpolate(start.x, stop.x, fraction),
    y: interpolate(start.y, stop.y, fraction),
  };
}

function directionOfVector(p: Point): Point {
  return directionVectorXY(p.x, p.y);
}

class RoundedCorner {
  readonly p0: Point;
  readonly p1: Point;
  readonly p2: Point;
  readonly d1: Point;
  readonly d2: Point;
  readonly cornerRadius: number;
  readonly smoothing: number;
  readonly cosAngle: number;
  readonly sinAngle: number;
  readonly expectedRoundCut: number;
  center: Point = ZERO;

  constructor(p0: Point, p1: Point, p2: Point, rounding: CornerRounding) {
    this.p0 = p0;
    this.p1 = p1;
    this.p2 = p2;
    const v01 = sub(p0, p1);
    const v21 = sub(p2, p1);
    const d01 = distance(v01.x, v01.y);
    const d21 = distance(v21.x, v21.y);
    if (d01 > 0 && d21 > 0) {
      this.d1 = divide(v01, d01);
      this.d2 = divide(v21, d21);
      this.cornerRadius = rounding.radius;
      this.smoothing = rounding.smoothing;
      this.cosAngle = dot(this.d1, this.d2);
      this.sinAngle = Math.sqrt(1 - square(this.cosAngle));
      // tan(A/2) = sin(A) / (1 + cos(A)) gives the cut along each side.
      this.expectedRoundCut =
        this.sinAngle > 1e-3 ? (this.cornerRadius * (this.cosAngle + 1)) / this.sinAngle : 0;
    } else {
      this.d1 = ZERO;
      this.d2 = ZERO;
      this.cornerRadius = 0;
      this.smoothing = 0;
      this.cosAngle = 0;
      this.sinAngle = 0;
      this.expectedRoundCut = 0;
    }
  }

  get expectedCut(): number {
    return (1 + this.smoothing) * this.expectedRoundCut;
  }

  getCubics(allowedCut0: number, allowedCut1 = allowedCut0): Cubic[] {
    const allowedCut = Math.min(allowedCut0, allowedCut1);
    if (
      this.expectedRoundCut < DISTANCE_EPSILON ||
      allowedCut < DISTANCE_EPSILON ||
      this.cornerRadius < DISTANCE_EPSILON
    ) {
      this.center = this.p1;
      return [Cubic.straightLine(this.p1.x, this.p1.y, this.p1.x, this.p1.y)];
    }

    const actualRoundCut = Math.min(allowedCut, this.expectedRoundCut);
    const actualSmoothing0 = this.actualSmoothing(allowedCut0);
    const actualSmoothing1 = this.actualSmoothing(allowedCut1);
    const actualR = (this.cornerRadius * actualRoundCut) / this.expectedRoundCut;
    const centerDistance = Math.sqrt(square(actualR) + square(actualRoundCut));
    const bisector = directionOfVector(divide(add(this.d1, this.d2), 2));
    this.center = add(this.p1, scale(bisector, centerDistance));

    const circleIntersection0 = add(this.p1, scale(this.d1, actualRoundCut));
    const circleIntersection2 = add(this.p1, scale(this.d2, actualRoundCut));
    const flanking0 = this.computeFlankingCurve(
      actualRoundCut,
      actualSmoothing0,
      this.p1,
      this.p0,
      circleIntersection0,
      circleIntersection2,
      this.center,
      actualR,
    );
    const flanking2 = this.computeFlankingCurve(
      actualRoundCut,
      actualSmoothing1,
      this.p1,
      this.p2,
      circleIntersection2,
      circleIntersection0,
      this.center,
      actualR,
    ).reverse();
    return [
      flanking0,
      Cubic.circularArc(
        this.center.x,
        this.center.y,
        flanking0.anchor1X,
        flanking0.anchor1Y,
        flanking2.anchor0X,
        flanking2.anchor0Y,
      ),
      flanking2,
    ];
  }

  private actualSmoothing(allowedCut: number): number {
    if (allowedCut > this.expectedCut) {
      return this.smoothing;
    }
    if (allowedCut > this.expectedRoundCut) {
      return (
        (this.smoothing * (allowedCut - this.expectedRoundCut)) /
        (this.expectedCut - this.expectedRoundCut)
      );
    }
    return 0;
  }

  private computeFlankingCurve(
    actualRoundCut: number,
    actualSmoothing: number,
    corner: Point,
    sideStart: Point,
    circleSegmentIntersection: Point,
    otherCircleSegmentIntersection: Point,
    circleCenter: Point,
    actualR: number,
  ): Cubic {
    const sideDirection = directionOfVector(sub(sideStart, corner));
    const curveStart = add(corner, scale(sideDirection, actualRoundCut * (1 + actualSmoothing)));
    const midpoint = divide(add(circleSegmentIntersection, otherCircleSegmentIntersection), 2);
    const p = interpolatePoint(circleSegmentIntersection, midpoint, actualSmoothing);
    const curveEnd = add(
      circleCenter,
      scale(directionVectorXY(p.x - circleCenter.x, p.y - circleCenter.y), actualR),
    );
    const circleTangent = rotate90(sub(curveEnd, circleCenter));
    const anchorEnd =
      this.lineIntersection(sideStart, sideDirection, curveEnd, circleTangent) ??
      circleSegmentIntersection;
    const anchorStart = divide(add(curveStart, scale(anchorEnd, 2)), 3);
    return new Cubic(
      curveStart.x,
      curveStart.y,
      anchorStart.x,
      anchorStart.y,
      anchorEnd.x,
      anchorEnd.y,
      curveEnd.x,
      curveEnd.y,
    );
  }

  private lineIntersection(p0: Point, d0: Point, p1: Point, d1: Point): Point | undefined {
    const rotatedD1 = rotate90(d1);
    const den = dot(d0, rotatedD1);
    if (Math.abs(den) < DISTANCE_EPSILON) {
      return undefined;
    }
    const num = dot(sub(p1, p0), rotatedD1);
    if (Math.abs(den) < DISTANCE_EPSILON * Math.abs(num)) {
      return undefined;
    }
    const k = num / den;
    return add(p0, scale(d0, k));
  }
}

function verticesFromNumVerts(
  numVertices: number,
  radius: number,
  centerX: number,
  centerY: number,
): number[] {
  const result: number[] = [];
  for (let i = 0; i < numVertices; i++) {
    const angle = (Math.PI / numVertices) * 2 * i;
    const vertex = radialToCartesian(radius, angle, { x: centerX, y: centerY });
    result.push(vertex.x, vertex.y);
  }
  return result;
}

function starVerticesFromNumVerts(
  numVerticesPerRadius: number,
  radius: number,
  innerRadius: number,
  centerX: number,
  centerY: number,
): number[] {
  const result: number[] = [];
  for (let i = 0; i < numVerticesPerRadius; i++) {
    const outerAngle = (Math.PI / numVerticesPerRadius) * 2 * i;
    const outer = radialToCartesian(radius, outerAngle);
    result.push(outer.x + centerX, outer.y + centerY);
    const innerAngle = (Math.PI / numVerticesPerRadius) * (2 * i + 1);
    const inner = radialToCartesian(innerRadius, innerAngle);
    result.push(inner.x + centerX, inner.y + centerY);
  }
  return result;
}

function calculateCenter(vertices: readonly number[]): Point {
  let cumulativeX = 0;
  let cumulativeY = 0;
  for (let index = 0; index < vertices.length; index += 2) {
    const x = vertices[index];
    const y = vertices[index + 1];
    if (x === undefined || y === undefined) {
      break;
    }
    cumulativeX += x;
    cumulativeY += y;
  }
  const count = vertices.length / 2;
  return { x: cumulativeX / count, y: cumulativeY / count };
}

export interface NumVerticesOptions {
  radius?: number | undefined;
  centerX?: number | undefined;
  centerY?: number | undefined;
  rounding?: CornerRounding | undefined;
  perVertexRounding?: readonly CornerRounding[] | undefined;
}

export interface VerticesOptions {
  rounding?: CornerRounding | undefined;
  perVertexRounding?: readonly CornerRounding[] | undefined;
  centerX?: number | undefined;
  centerY?: number | undefined;
}

export interface FeatureOptions {
  centerX?: number | undefined;
  centerY?: number | undefined;
}

export interface StarOptions {
  radius?: number | undefined;
  innerRadius?: number | undefined;
  rounding?: CornerRounding | undefined;
  innerRounding?: CornerRounding | undefined;
  perVertexRounding?: readonly CornerRounding[] | undefined;
  centerX?: number | undefined;
  centerY?: number | undefined;
}

export class RoundedPolygon {
  readonly features: readonly Feature[];
  readonly center: Point;
  readonly cubics: readonly Cubic[];

  private constructor(features: readonly Feature[], center: Point) {
    if (features.length < 2) {
      throw new Error("Polygons must have at least 2 features");
    }
    this.features = features;
    this.center = center;
    this.cubics = RoundedPolygon.buildCubics(features, center);
    let prevCubic = this.cubics[this.cubics.length - 1];
    for (const cubic of this.cubics) {
      if (prevCubic === undefined) {
        break;
      }
      if (
        Math.abs(cubic.anchor0X - prevCubic.anchor1X) > DISTANCE_EPSILON ||
        Math.abs(cubic.anchor0Y - prevCubic.anchor1Y) > DISTANCE_EPSILON
      ) {
        throw new Error(
          "RoundedPolygon must be contiguous, with the anchor points of all curves matching " +
            "the anchor points of the preceding and succeeding cubics",
        );
      }
      prevCubic = cubic;
    }
  }

  private static buildCubics(features: readonly Feature[], center: Point): Cubic[] {
    const cubics: Cubic[] = [];
    let firstCubic: Cubic | undefined;
    let lastCubic: Cubic | undefined;
    let firstFeatureSplitStart: Cubic[] | undefined;
    let firstFeatureSplitEnd: Cubic[] | undefined;
    const firstFeature = features[0];
    if (firstFeature !== undefined && firstFeature.cubics.length === 3) {
      const centerCubic = firstFeature.cubics[1];
      const first = firstFeature.cubics[0];
      const last = firstFeature.cubics[2];
      if (centerCubic !== undefined && first !== undefined && last !== undefined) {
        const [start, end] = centerCubic.split(0.5);
        firstFeatureSplitStart = [first, start];
        firstFeatureSplitEnd = [end, last];
      }
    }
    for (let i = 0; i <= features.length; i++) {
      let featureCubics: readonly Cubic[];
      if (i === 0 && firstFeatureSplitEnd !== undefined) {
        featureCubics = firstFeatureSplitEnd;
      } else if (i === features.length) {
        if (firstFeatureSplitStart !== undefined) {
          featureCubics = firstFeatureSplitStart;
        } else {
          break;
        }
      } else {
        const feature = features[i];
        if (feature === undefined) {
          break;
        }
        featureCubics = feature.cubics;
      }
      for (const cubic of featureCubics) {
        if (!cubic.zeroLength()) {
          if (lastCubic !== undefined) {
            cubics.push(lastCubic);
          }
          lastCubic = cubic;
          if (firstCubic === undefined) {
            firstCubic = cubic;
          }
        } else if (lastCubic !== undefined) {
          // Keep the outline closed across dropped zero-length curves.
          lastCubic = lastCubic.withAnchor1(cubic.anchor1X, cubic.anchor1Y);
        }
      }
    }
    if (lastCubic !== undefined && firstCubic !== undefined) {
      cubics.push(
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
    } else {
      cubics.push(Cubic.empty(center.x, center.y));
    }
    return cubics;
  }

  static fromNumVertices(numVertices: number, options: NumVerticesOptions = {}): RoundedPolygon {
    if (numVertices < 3) {
      throw new Error("Polygons must have at least 3 vertices");
    }
    const centerX = options.centerX ?? 0;
    const centerY = options.centerY ?? 0;
    const vertices = verticesFromNumVerts(numVertices, options.radius ?? 1, centerX, centerY);
    return RoundedPolygon.fromVertices(vertices, {
      rounding: options.rounding ?? UNROUNDED,
      perVertexRounding: options.perVertexRounding,
      centerX,
      centerY,
    });
  }

  static fromVertices(vertices: readonly number[], options: VerticesOptions = {}): RoundedPolygon {
    if (vertices.length < 6) {
      throw new Error("Polygons must have at least 3 vertices");
    }
    if (vertices.length % 2 === 1) {
      throw new Error("The vertices array should have even size");
    }
    const rounding = options.rounding ?? UNROUNDED;
    const perVertexRounding = options.perVertexRounding;
    const n = vertices.length / 2;
    if (perVertexRounding !== undefined && perVertexRounding.length !== n) {
      throw new Error(
        "perVertexRounding must be either omitted or the same size as the number of vertices",
      );
    }

    const roundedCorners: RoundedCorner[] = [];
    for (let i = 0; i < n; i++) {
      const vtxRounding = perVertexRounding?.[i] ?? rounding;
      const prevIndex = ((i + n - 1) % n) * 2;
      const nextIndex = ((i + 1) % n) * 2;
      roundedCorners.push(
        new RoundedCorner(
          vertexAt(vertices, prevIndex),
          vertexAt(vertices, i * 2),
          vertexAt(vertices, nextIndex),
          vtxRounding,
        ),
      );
    }

    // Each side (i -> i+1) shares its length between the two corners: rounding
    // first, then smoothing if space remains.
    const cutAdjusts: Array<[number, number]> = [];
    for (let ix = 0; ix < n; ix++) {
      const current = roundedCorners[ix];
      const next = roundedCorners[(ix + 1) % n];
      if (current === undefined || next === undefined) {
        throw new Error("Missing rounded corner");
      }
      const expectedRoundCut = current.expectedRoundCut + next.expectedRoundCut;
      const expectedCut = current.expectedCut + next.expectedCut;
      const vtx = vertexAt(vertices, ix * 2);
      const nextVtx = vertexAt(vertices, ((ix + 1) % n) * 2);
      const sideSize = distance(vtx.x - nextVtx.x, vtx.y - nextVtx.y);
      if (expectedRoundCut > sideSize) {
        cutAdjusts.push([sideSize / expectedRoundCut, 0]);
      } else if (expectedCut > sideSize) {
        cutAdjusts.push([1, (sideSize - expectedRoundCut) / (expectedCut - expectedRoundCut)]);
      } else {
        cutAdjusts.push([1, 1]);
      }
    }

    const corners: Cubic[][] = [];
    for (let i = 0; i < n; i++) {
      const corner = roundedCorners[i];
      if (corner === undefined) {
        throw new Error("Missing rounded corner");
      }
      const allowedCuts: number[] = [];
      for (let delta = 0; delta <= 1; delta++) {
        const adjust = cutAdjusts[(i + n - 1 + delta) % n];
        if (adjust === undefined) {
          throw new Error("Missing cut adjustment");
        }
        const [roundCutRatio, cutRatio] = adjust;
        allowedCuts.push(
          corner.expectedRoundCut * roundCutRatio +
            (corner.expectedCut - corner.expectedRoundCut) * cutRatio,
        );
      }
      const cut0 = allowedCuts[0] ?? 0;
      const cut1 = allowedCuts[1] ?? cut0;
      corners.push(corner.getCubics(cut0, cut1));
    }

    const tempFeatures: Feature[] = [];
    for (let i = 0; i < n; i++) {
      const cornerCubics = corners[i];
      const nextCornerCubics = corners[(i + 1) % n];
      const lastCorner = cornerCubics?.[cornerCubics.length - 1];
      const firstNext = nextCornerCubics?.[0];
      if (cornerCubics === undefined || lastCorner === undefined || firstNext === undefined) {
        throw new Error("Missing corner cubics");
      }
      const prevVtxIndex = (i + n - 1) % n;
      const nextVtxIndex = (i + 1) % n;
      const currVertex = vertexAt(vertices, i * 2);
      const prevVertex = vertexAt(vertices, prevVtxIndex * 2);
      const nextVertex = vertexAt(vertices, nextVtxIndex * 2);
      const isConvex =
        (currVertex.x - prevVertex.x) * (nextVertex.y - currVertex.y) -
          (currVertex.y - prevVertex.y) * (nextVertex.x - currVertex.x) >
        0;
      tempFeatures.push(Feature.corner(cornerCubics, isConvex));
      tempFeatures.push(
        Feature.edge([
          Cubic.straightLine(
            lastCorner.anchor1X,
            lastCorner.anchor1Y,
            firstNext.anchor0X,
            firstNext.anchor0Y,
          ),
        ]),
      );
    }

    const cx = options.centerX;
    const cy = options.centerY;
    const center =
      cx === undefined || cy === undefined ? calculateCenter(vertices) : { x: cx, y: cy };
    return new RoundedPolygon(tempFeatures, center);
  }

  static fromFeatures(features: readonly Feature[], options: FeatureOptions = {}): RoundedPolygon {
    if (features.length < 2) {
      throw new Error("Polygons must have at least 2 features");
    }
    const vertices: number[] = [];
    for (const feature of features) {
      for (const cubic of feature.cubics) {
        vertices.push(cubic.anchor0X, cubic.anchor0Y);
      }
    }
    const computed = calculateCenter(vertices);
    const cx =
      options.centerX === undefined || Number.isNaN(options.centerX) ? computed.x : options.centerX;
    const cy =
      options.centerY === undefined || Number.isNaN(options.centerY) ? computed.y : options.centerY;
    return new RoundedPolygon(features, { x: cx, y: cy });
  }

  get centerX(): number {
    return this.center.x;
  }

  get centerY(): number {
    return this.center.y;
  }

  transformed(f: PointTransformer): RoundedPolygon {
    const center = f(this.center.x, this.center.y);
    return new RoundedPolygon(
      this.features.map((feature) => feature.transformed(f)),
      center,
    );
  }

  /** Moves and scales this shape into the unit square, centered when not square. */
  normalized(): RoundedPolygon {
    const bounds = this.calculateBounds(true);
    const width = bounds[2] - bounds[0];
    const height = bounds[3] - bounds[1];
    const side = Math.max(width, height);
    const offsetX = (side - width) / 2 - bounds[0];
    const offsetY = (side - height) / 2 - bounds[1];
    return this.transformed((x, y) => ({
      x: (x + offsetX) / side,
      y: (y + offsetY) / side,
    }));
  }

  calculateBounds(approximate = true): Bounds {
    let minX = Number.POSITIVE_INFINITY;
    let minY = Number.POSITIVE_INFINITY;
    let maxX = Number.NEGATIVE_INFINITY;
    let maxY = Number.NEGATIVE_INFINITY;
    for (const cubic of this.cubics) {
      const bounds = cubic.calculateBounds(approximate);
      minX = Math.min(minX, bounds[0]);
      minY = Math.min(minY, bounds[1]);
      maxX = Math.max(maxX, bounds[2]);
      maxY = Math.max(maxY, bounds[3]);
    }
    return [minX, minY, maxX, maxY];
  }

  /** Square bounds large enough to hold the shape at any rotation. */
  calculateMaxBounds(): Bounds {
    let maxDistSquared = 0;
    for (const cubic of this.cubics) {
      const anchorDistance = distanceSquared(
        cubic.anchor0X - this.centerX,
        cubic.anchor0Y - this.centerY,
      );
      const middle = cubic.pointOnCurve(0.5);
      const middleDistance = distanceSquared(middle.x - this.centerX, middle.y - this.centerY);
      maxDistSquared = Math.max(maxDistSquared, anchorDistance, middleDistance);
    }
    const radius = Math.sqrt(maxDistSquared);
    return [
      this.centerX - radius,
      this.centerY - radius,
      this.centerX + radius,
      this.centerY + radius,
    ];
  }
}

function vertexAt(vertices: readonly number[], index: number): RoundedCornerPoint {
  const x = vertices[index];
  const y = vertices[index + 1];
  if (x === undefined || y === undefined) {
    throw new Error("Vertex index out of range");
  }
  return { x, y };
}

/** A circle approximated by a rounded polygon (reference default: 10 vertices is common, API default 8). */
export function circle(numVertices = 8, radius = 1, centerX = 0, centerY = 0): RoundedPolygon {
  if (numVertices < 3) {
    throw new Error("Circle must have at least three vertices");
  }
  const theta = Math.PI / numVertices;
  const polygonRadius = radius / Math.cos(theta);
  return RoundedPolygon.fromNumVertices(numVertices, {
    radius: polygonRadius,
    centerX,
    centerY,
    rounding: cornerRounding(radius, 0),
  });
}

export function rectangle(
  width = 2,
  height = 2,
  rounding: CornerRounding = UNROUNDED,
  perVertexRounding?: readonly CornerRounding[],
  centerX = 0,
  centerY = 0,
): RoundedPolygon {
  const left = centerX - width / 2;
  const top = centerY - height / 2;
  const right = centerX + width / 2;
  const bottom = centerY + height / 2;
  return RoundedPolygon.fromVertices([right, bottom, left, bottom, left, top, right, top], {
    rounding,
    perVertexRounding,
    centerX,
    centerY,
  });
}

export function star(numVerticesPerRadius: number, options: StarOptions = {}): RoundedPolygon {
  const radius = options.radius ?? 1;
  const innerRadius = options.innerRadius ?? 0.5;
  if (radius <= 0 || innerRadius <= 0) {
    throw new Error("Star radii must both be greater than 0");
  }
  if (innerRadius >= radius) {
    throw new Error("innerRadius must be less than radius");
  }
  const rounding = options.rounding ?? UNROUNDED;
  const centerX = options.centerX ?? 0;
  const centerY = options.centerY ?? 0;
  let perVertexRounding = options.perVertexRounding;
  if (perVertexRounding === undefined && options.innerRounding !== undefined) {
    const innerRounding = options.innerRounding;
    const generated: CornerRounding[] = [];
    for (let i = 0; i < numVerticesPerRadius; i++) {
      generated.push(rounding, innerRounding);
    }
    perVertexRounding = generated;
  }
  return RoundedPolygon.fromVertices(
    starVerticesFromNumVerts(numVerticesPerRadius, radius, innerRadius, centerX, centerY),
    { rounding, perVertexRounding, centerX, centerY },
  );
}

export function pill(
  width = 2,
  height = 1,
  smoothing = 0,
  centerX = 0,
  centerY = 0,
): RoundedPolygon {
  if (width <= 0 || height <= 0) {
    throw new Error("Pill shapes must have positive width and height");
  }
  const wHalf = width / 2;
  const hHalf = height / 2;
  return RoundedPolygon.fromVertices(
    [
      wHalf + centerX,
      hHalf + centerY,
      -wHalf + centerX,
      hHalf + centerY,
      -wHalf + centerX,
      -hHalf + centerY,
      wHalf + centerX,
      -hHalf + centerY,
    ],
    {
      rounding: cornerRounding(Math.min(wHalf, hHalf), smoothing),
      centerX,
      centerY,
    },
  );
}
