/**
 * SVG path serialization for sampled morph outlines. Used by the SVG, Canvas
 * (Path2D) and CSS clip-path renderers so every backend draws identical geometry.
 */

import type { Cubic } from "./cubic.js";
import type { Point } from "./math.js";

export type CoordinateMapper = (x: number, y: number) => Point;

function formatNumber(value: number, precision: number): string {
  const rounded = value.toFixed(precision);
  // Avoid "-0.00" so path strings stay canonical between renders and tests.
  return Number(rounded) === 0 ? "0" : rounded;
}

/** Serializes a closed cubic outline into an SVG path string. */
export function cubicsToSvgPath(
  cubics: readonly Cubic[],
  map?: CoordinateMapper,
  precision = 3,
): string {
  const first = cubics[0];
  if (first === undefined) {
    return "";
  }
  const mapPoint = (x: number, y: number): Point => (map === undefined ? { x, y } : map(x, y));
  const start = mapPoint(first.anchor0X, first.anchor0Y);
  let path = `M${formatNumber(start.x, precision)} ${formatNumber(start.y, precision)}`;
  for (const cubic of cubics) {
    const c0 = mapPoint(cubic.control0X, cubic.control0Y);
    const c1 = mapPoint(cubic.control1X, cubic.control1Y);
    const a1 = mapPoint(cubic.anchor1X, cubic.anchor1Y);
    path +=
      `C${formatNumber(c0.x, precision)} ${formatNumber(c0.y, precision)} ` +
      `${formatNumber(c1.x, precision)} ${formatNumber(c1.y, precision)} ` +
      `${formatNumber(a1.x, precision)} ${formatNumber(a1.y, precision)}`;
  }
  return `${path}Z`;
}
