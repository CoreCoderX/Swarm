/**
 * Zero-allocation-in-the-loop SVG path builder for a morphed outline. Uses the
 * engine's forEachCubic with one reusable Cubic and writes coordinates into a
 * plain string; the SVG path and CSS clip-path renderers share it.
 */

import { Cubic } from "./cubic.js";
import type { Morph } from "./morph.js";

function coord(value: number, precision: number): string {
  const rounded = value.toFixed(precision);
  return Number(rounded) === 0 ? "0" : rounded;
}

export class MorphPathBuilder {
  private readonly reusable = new Cubic(0, 0, 0, 0, 0, 0, 0, 0);

  /**
   * Maps unit shape coordinates into a square: px = offset + unit * scale.
   */
  build(morph: Morph, t: number, offset: number, scale: number, precision: number): string {
    let path = "";
    let first = true;
    morph.forEachCubic(t, this.reusable, (cubic) => {
      if (first) {
        first = false;
        const x = offset + cubic.anchor0X * scale;
        const y = offset + cubic.anchor0Y * scale;
        path = `M${coord(x, precision)} ${coord(y, precision)}`;
      }
      const c0x = offset + cubic.control0X * scale;
      const c0y = offset + cubic.control0Y * scale;
      const c1x = offset + cubic.control1X * scale;
      const c1y = offset + cubic.control1Y * scale;
      const a1x = offset + cubic.anchor1X * scale;
      const a1y = offset + cubic.anchor1Y * scale;
      path +=
        `C${coord(c0x, precision)} ${coord(c0y, precision)} ` +
        `${coord(c1x, precision)} ${coord(c1y, precision)} ` +
        `${coord(a1x, precision)} ${coord(a1y, precision)}`;
    });
    return first ? "" : `${path}Z`;
  }
}
