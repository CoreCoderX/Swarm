/**
 * Shape features for the morph engine.
 *
 * Port of `Features.kt` from `androidx.graphics.shapes` 1.1.0 (Apache-2.0, The
 * Android Open Source Project). A feature groups contiguous cubics into an edge
 * or a (convex/concave) corner so that {@link Morph} can match meaningful
 * outline parts between two shapes.
 */

import type { Cubic, PointTransformer } from "./cubic.js";

export type FeatureKind = "edge" | "corner";

export class Feature {
  readonly cubics: readonly Cubic[];
  readonly kind: FeatureKind;
  /** True for corners that turn outward; always false for edges. */
  readonly convex: boolean;

  private constructor(cubics: readonly Cubic[], kind: FeatureKind, convex: boolean) {
    this.cubics = cubics;
    this.kind = kind;
    this.convex = convex;
  }

  static edge(cubics: readonly Cubic[]): Feature {
    return new Feature(cubics, "edge", false);
  }

  static corner(cubics: readonly Cubic[], convex: boolean): Feature {
    return new Feature(cubics, "corner", convex);
  }

  get isCorner(): boolean {
    return this.kind === "corner";
  }

  get isEdge(): boolean {
    return this.kind === "edge";
  }

  get isConvexCorner(): boolean {
    return this.kind === "corner" && this.convex;
  }

  get isConcaveCorner(): boolean {
    return this.kind === "corner" && !this.convex;
  }

  transformed(f: PointTransformer): Feature {
    return new Feature(
      this.cubics.map((cubic) => cubic.transformed(f)),
      this.kind,
      this.convex,
    );
  }

  reversed(): Feature {
    const reversedCubics = [...this.cubics].reverse().map((cubic) => cubic.reverse());
    // Mirrors the reference library: reversing a corner flips its convexity.
    return new Feature(reversedCubics, this.kind, this.kind === "corner" ? !this.convex : false);
  }
}
