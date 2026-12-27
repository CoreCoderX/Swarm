/**
 * Geometry primitives for the Material 3 Expressive shape engine.
 *
 * This is a TypeScript port of `androidx.graphics.shapes` 1.1.0 (Apache-2.0,
 * The Android Open Source Project): `Utils.kt`, `Point.kt` and `Cubic.kt`.
 * The port keeps the Kotlin algorithm structure and constants so that the
 * output matches the reference library within float rounding.
 */

/** A 2D point or vector. */
export interface Point {
  readonly x: number;
  readonly y: number;
}

/** Axis-aligned bounds: left, top, right, bottom. */
export type Bounds = [number, number, number, number];

/** Distance below which two points are treated as identical. */
export const DISTANCE_EPSILON = 1e-4;
/** Angular epsilon used when matching morph segment ends. */
export const ANGLE_EPSILON = 1e-6;
/** Relaxed tolerance for perceptual collinearity checks. */
export const RELAXED_DISTANCE_EPSILON = 5e-3;

export const ZERO: Point = { x: 0, y: 0 };

export function point(x: number, y: number): Point {
  return { x, y };
}

export function add(a: Point, b: Point): Point {
  return { x: a.x + b.x, y: a.y + b.y };
}

export function sub(a: Point, b: Point): Point {
  return { x: a.x - b.x, y: a.y - b.y };
}

export function scale(a: Point, factor: number): Point {
  return { x: a.x * factor, y: a.y * factor };
}

export function divide(a: Point, divisor: number): Point {
  return { x: a.x / divisor, y: a.y / divisor };
}

export function dot(a: Point, b: Point): number {
  return a.x * b.x + a.y * b.y;
}

export function distance(x: number, y: number): number {
  return Math.sqrt(x * x + y * y);
}

export function distanceSquared(x: number, y: number): number {
  return x * x + y * y;
}

export function square(x: number): number {
  return x * x;
}

/** Returns a unit vector pointing in the direction of (x, y). */
export function directionVectorXY(x: number, y: number): Point {
  const d = distance(x, y);
  if (!(d > 0)) {
    throw new Error("Required distance greater than zero");
  }
  return { x: x / d, y: y / d };
}

export function directionVectorAngle(angleRadians: number): Point {
  return { x: Math.cos(angleRadians), y: Math.sin(angleRadians) };
}

export function radialToCartesian(
  radius: number,
  angleRadians: number,
  center: Point = ZERO,
): Point {
  const direction = directionVectorAngle(angleRadians);
  return { x: direction.x * radius + center.x, y: direction.y * radius + center.y };
}

export function rotate90(p: Point): Point {
  return { x: -p.y, y: p.x };
}

/** Linear interpolation that stays exact at the endpoints. */
export function interpolate(start: number, stop: number, fraction: number): number {
  return (1 - fraction) * start + fraction * stop;
}

/** Modulo that always returns a value in [0, mod). */
export function positiveModulo(num: number, mod: number): number {
  return ((num % mod) + mod) % mod;
}

/** Returns whether C lies on the line AB within an absolute or relative tolerance. */
export function collinearIsh(
  aX: number,
  aY: number,
  bX: number,
  bY: number,
  cX: number,
  cY: number,
  tolerance = DISTANCE_EPSILON,
): boolean {
  const ab = rotate90({ x: bX - aX, y: bY - aY });
  const ac = { x: cX - aX, y: cY - aY };
  const product = Math.abs(dot(ab, ac));
  const relativeTolerance = tolerance * distance(ab.x, ab.y) * distance(ac.x, ac.y);
  return product < tolerance || product < relativeTolerance;
}

/** True when prev -> current -> next turns clockwise (a convex corner in screen space). */
export function convex(previous: Point, current: Point, next: Point): boolean {
  const incoming = sub(current, previous);
  const outgoing = sub(next, current);
  return incoming.x * outgoing.y - incoming.y * outgoing.x > 0;
}
