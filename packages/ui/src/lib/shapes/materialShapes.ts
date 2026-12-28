/**
 * Material 3 Expressive shapes built with the ported shape engine.
 *
 * The recipes mirror `androidx.compose.material3.MaterialShapes`
 * (androidx-main, fetched 2026-12-28) for the seven default indeterminate
 * loading-indicator shapes plus Circle and Square. Compose `Offset`/`Matrix`
 * helpers are replaced with equivalent float math; the polygon construction and
 * normalization call the same engine functions as the Kotlin library.
 */

import type { PointTransformer } from "./cubic.js";
import { Morph } from "./morph.js";
import {
  RoundedPolygon,
  circle,
  cornerRounding,
  rectangle,
  star,
  type CornerRounding,
} from "./roundedPolygon.js";

interface ShapePoint {
  readonly x: number;
  readonly y: number;
  readonly rounding: CornerRounding;
}

function pointNRound(
  x: number,
  y: number,
  rounding: CornerRounding = cornerRounding(),
): ShapePoint {
  return { x, y, rounding };
}

function requireAt<T>(items: readonly T[], index: number): T {
  const item = items[index];
  if (item === undefined) {
    throw new Error(`Shape index ${index} out of range`);
  }
  return item;
}

function rotatePoint(
  x: number,
  y: number,
  degrees: number,
  cx = 0,
  cy = 0,
): { x: number; y: number } {
  const radians = (degrees * Math.PI) / 180;
  const cos = Math.cos(radians);
  const sin = Math.sin(radians);
  const ox = x - cx;
  const oy = y - cy;
  return { x: ox * cos - oy * sin + cx, y: ox * sin + oy * cos + cy };
}

function rotate(degrees: number): PointTransformer {
  return (x, y) => rotatePoint(x, y, degrees);
}

function scale(sx: number, sy: number): PointTransformer {
  return (x, y) => ({ x: x * sx, y: y * sy });
}

function doRepeat(
  points: readonly ShapePoint[],
  reps: number,
  cx: number,
  cy: number,
  mirroring: boolean,
): ShapePoint[] {
  const result: ShapePoint[] = [];
  if (mirroring) {
    const n = points.length;
    const angles: number[] = [];
    const distances: number[] = [];
    for (const point of points) {
      const dx = point.x - cx;
      const dy = point.y - cy;
      angles.push((Math.atan2(dy, dx) * 180) / Math.PI);
      distances.push(Math.sqrt(dx * dx + dy * dy));
    }
    const actualReps = reps * 2;
    const sectionAngle = 360 / actualReps;
    for (let it = 0; it < actualReps; it++) {
      for (let index = 0; index < n; index++) {
        const i = it % 2 === 0 ? index : n - 1 - index;
        if (i > 0 || it % 2 === 0) {
          const angleDegrees =
            sectionAngle * it +
            (it % 2 === 0
              ? requireAt(angles, i)
              : sectionAngle - requireAt(angles, i) + 2 * requireAt(angles, 0));
          const a = (angleDegrees * Math.PI) / 180;
          const distance = requireAt(distances, i);
          result.push({
            x: Math.cos(a) * distance + cx,
            y: Math.sin(a) * distance + cy,
            rounding: requireAt(points, i).rounding,
          });
        }
      }
    }
  } else {
    const np = points.length;
    for (let k = 0; k < np * reps; k++) {
      const point = requireAt(points, k % np);
      const rotated = rotatePoint(point.x, point.y, (Math.floor(k / np) * 360) / reps, cx, cy);
      result.push({ x: rotated.x, y: rotated.y, rounding: point.rounding });
    }
  }
  return result;
}

interface CustomPolygonOptions {
  readonly centerX?: number;
  readonly centerY?: number;
  readonly mirroring?: boolean;
}

function customPolygon(
  points: readonly ShapePoint[],
  reps: number,
  options: CustomPolygonOptions = {},
): RoundedPolygon {
  const cx = options.centerX ?? 0.5;
  const cy = options.centerY ?? 0.5;
  const actual = doRepeat(points, reps, cx, cy, options.mirroring ?? false);
  const vertices: number[] = [];
  const perVertexRounding: CornerRounding[] = [];
  for (const point of actual) {
    vertices.push(point.x, point.y);
    perVertexRounding.push(point.rounding);
  }
  return RoundedPolygon.fromVertices(vertices, {
    perVertexRounding,
    centerX: cx,
    centerY: cy,
  });
}

const cornerRound15 = cornerRounding(0.15);
const cornerRound30 = cornerRounding(0.3);
const cornerRound50 = cornerRounding(0.5);

/** Normalized Material 3 Expressive shapes used by the T0.6 prototypes. */
export interface MaterialShapes {
  readonly circle: RoundedPolygon;
  readonly square: RoundedPolygon;
  readonly oval: RoundedPolygon;
  readonly pill: RoundedPolygon;
  readonly pentagon: RoundedPolygon;
  readonly sunny: RoundedPolygon;
  readonly cookie4: RoundedPolygon;
  readonly cookie9: RoundedPolygon;
  readonly softBurst: RoundedPolygon;
}

export function createMaterialShapes(): MaterialShapes {
  const circleShape = circle(10).normalized();
  const squareShape = rectangle(1, 1, cornerRound30, undefined, 0, 0).normalized();
  const ovalShape = circle(10).transformed(scale(1, 0.64)).transformed(rotate(-45)).normalized();
  const pillShape = customPolygon(
    [
      pointNRound(0.961, 0.039, cornerRounding(0.426)),
      pointNRound(1.001, 0.428),
      pointNRound(1.0, 0.609, cornerRounding(1.0)),
    ],
    2,
    { mirroring: true },
  ).normalized();
  const pentagonShape = customPolygon(
    [
      pointNRound(0.5, -0.009, cornerRounding(0.172)),
      pointNRound(1.03, 0.365, cornerRounding(0.164)),
      pointNRound(0.828, 0.97, cornerRounding(0.169)),
    ],
    1,
    { mirroring: true },
  ).normalized();
  const sunnyShape = star(8, { radius: 1, innerRadius: 0.8, rounding: cornerRound15 }).normalized();
  const cookie4Shape = customPolygon(
    [
      pointNRound(1.237, 1.236, cornerRounding(0.258)),
      pointNRound(0.5, 0.918, cornerRounding(0.233)),
    ],
    4,
  ).normalized();
  const cookie9Shape = star(9, { radius: 1, innerRadius: 0.8, rounding: cornerRound50 })
    .transformed(rotate(-90))
    .normalized();
  const softBurstShape = customPolygon(
    [
      pointNRound(0.193, 0.277, cornerRounding(0.053)),
      pointNRound(0.176, 0.055, cornerRounding(0.053)),
    ],
    10,
  ).normalized();

  return {
    circle: circleShape,
    square: squareShape,
    oval: ovalShape,
    pill: pillShape,
    pentagon: pentagonShape,
    sunny: sunnyShape,
    cookie4: cookie4Shape,
    cookie9: cookie9Shape,
    softBurst: softBurstShape,
  };
}

export type MaterialShapeKey = keyof MaterialShapes;

/** Order of the default Material 3 indeterminate loading indicator shapes. */
export const INDETERMINATE_LOADING_ORDER: readonly MaterialShapeKey[] = [
  "softBurst",
  "cookie9",
  "pentagon",
  "pill",
  "sunny",
  "cookie4",
  "oval",
];

/**
 * Order of the default Material 3 determinate loading indicator shapes. Compose
 * pre-rotates the circle by 360/20 degrees before morphing; callers that build
 * the determinate indicator should apply that rotation themselves.
 */
export const DETERMINATE_LOADING_ORDER: readonly MaterialShapeKey[] = ["circle", "softBurst"];

/** Builds one Morph per consecutive pair (and optionally last -> first). */
export function buildMorphSequence(
  polygons: readonly RoundedPolygon[],
  circular: boolean,
): Morph[] {
  const morphs: Morph[] = [];
  for (let i = 0; i < polygons.length; i++) {
    const current = polygons[i];
    if (current === undefined) {
      continue;
    }
    if (i + 1 < polygons.length) {
      const next = polygons[i + 1];
      if (next !== undefined) {
        morphs.push(new Morph(current, next));
      }
    } else if (circular) {
      const first = polygons[0];
      if (first !== undefined) {
        morphs.push(new Morph(current, first));
      }
    }
  }
  return morphs;
}
