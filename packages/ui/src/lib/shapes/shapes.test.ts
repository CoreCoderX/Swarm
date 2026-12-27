import { describe, expect, it } from "vitest";

import referenceJson from "../../../../../fixtures/m3e/reference.json";
import { Cubic } from "./cubic.js";
import { DoubleMapper, linearMap, progressDistance, progressInRange } from "./mapping.js";
import {
  INDETERMINATE_LOADING_ORDER,
  buildMorphSequence,
  createMaterialShapes,
  type MaterialShapeKey,
} from "./materialShapes.js";
import { Morph } from "./morph.js";
import { RoundedPolygon, circle, cornerRounding, pill, rectangle, star } from "./roundedPolygon.js";
import { cubicsToSvgPath } from "./svgPath.js";

interface ReferenceFeature {
  readonly type: "corner" | "edge";
  readonly convex: boolean;
  readonly cubics: readonly (readonly number[])[];
}

interface ReferenceShape {
  readonly center: readonly [number, number];
  readonly bounds: readonly number[];
  readonly maxBounds: readonly number[];
  readonly features: readonly ReferenceFeature[];
  readonly cubics: readonly (readonly number[])[];
}

interface ReferenceMorphSample {
  readonly t: number;
  readonly cubics: readonly (readonly number[])[];
}

interface ReferenceMorph {
  readonly from: MaterialShapeKey;
  readonly to: MaterialShapeKey;
  readonly samples: readonly ReferenceMorphSample[];
}

interface ReferenceData {
  readonly source: Record<string, string>;
  readonly shapes: Record<MaterialShapeKey, ReferenceShape>;
  readonly morphs: readonly ReferenceMorph[];
}

const reference = referenceJson as unknown as ReferenceData;

// Coordinates are normalized to 0..1. The Kotlin library computes in float32;
// the TypeScript port computes in float64. Measured against the golden file the
// largest deviation is about 1.1e-6 (just above a 1e-6 threshold), so 1e-5 keeps
// a roughly tenfold margin for float rounding while still catching logic drift.
const COORDINATE_TOLERANCE = 1e-5;

function cubicValues(cubic: Cubic): readonly number[] {
  return [
    cubic.anchor0X,
    cubic.anchor0Y,
    cubic.control0X,
    cubic.control0Y,
    cubic.control1X,
    cubic.control1Y,
    cubic.anchor1X,
    cubic.anchor1Y,
  ];
}

function expectCubicsClose(
  actual: readonly Cubic[],
  expected: readonly (readonly number[])[],
  context: string,
): void {
  expect(actual.length, `${context}: cubic count`).toBe(expected.length);
  let maxError = 0;
  let worst = "";
  for (let i = 0; i < expected.length; i++) {
    const expectedValues = expected[i];
    const actualCubic = actual[i];
    if (expectedValues === undefined || actualCubic === undefined) {
      throw new Error(`${context}: missing cubic ${i}`);
    }
    expect(expectedValues.length, `${context}: cubic ${i} width`).toBe(8);
    const actualValues = cubicValues(actualCubic);
    for (let k = 0; k < 8; k++) {
      const expectedValue = expectedValues[k];
      const actualValue = actualValues[k];
      if (expectedValue === undefined || actualValue === undefined) {
        throw new Error(`${context}: missing coordinate ${k} of cubic ${i}`);
      }
      const error = Math.abs(actualValue - expectedValue);
      if (error > maxError) {
        maxError = error;
        worst = `cubic ${i} coordinate ${k}`;
      }
      expect(
        error,
        `${context}: cubic ${i} coordinate ${k} (actual ${actualValue}, expected ${expectedValue})`,
      ).toBeLessThanOrEqual(COORDINATE_TOLERANCE);
    }
  }
  expect(maxError, `${context}: worst mismatch at ${worst}`).toBeLessThanOrEqual(
    COORDINATE_TOLERANCE,
  );
}

describe("Material 3 Expressive shape engine", () => {
  it("builds the seven indeterminate loading shapes plus circle and square", () => {
    const shapes = createMaterialShapes();
    expect(Object.keys(shapes).sort()).toEqual(Object.keys(reference.shapes).sort());
    const order = INDETERMINATE_LOADING_ORDER.map((key) => shapes[key]);
    expect(order).toHaveLength(7);
    const morphs = buildMorphSequence(order, true);
    expect(morphs).toHaveLength(7);
    expect(morphs.every((morph) => morph.matchCount > 0)).toBe(true);
  });

  it.each(Object.keys(reference.shapes) as MaterialShapeKey[])(
    "matches the Kotlin graphics-shapes 1.1.0 reference for %s",
    (name) => {
      const shapes = createMaterialShapes();
      const actual = shapes[name];
      const expected = reference.shapes[name];
      expect(actual.features.length, "feature count").toBe(expected.features.length);
      for (let i = 0; i < expected.features.length; i++) {
        const expectedFeature = expected.features[i];
        const actualFeature = actual.features[i];
        if (expectedFeature === undefined || actualFeature === undefined) {
          throw new Error(`missing feature ${i}`);
        }
        expect(actualFeature.kind, `feature ${i} kind`).toBe(expectedFeature.type);
        expect(actualFeature.convex, `feature ${i} convexity`).toBe(expectedFeature.convex);
        expectCubicsClose(actualFeature.cubics, expectedFeature.cubics, `${name} feature ${i}`);
      }
      expect(Math.abs(actual.centerX - expected.center[0])).toBeLessThanOrEqual(
        COORDINATE_TOLERANCE,
      );
      expect(Math.abs(actual.centerY - expected.center[1])).toBeLessThanOrEqual(
        COORDINATE_TOLERANCE,
      );
      const bounds = actual.calculateBounds(true);
      const maxBounds = actual.calculateMaxBounds();
      for (let i = 0; i < 4; i++) {
        const expectedBound = expected.bounds[i];
        const expectedMax = expected.maxBounds[i];
        const actualBound = bounds[i];
        const actualMax = maxBounds[i];
        if (
          expectedBound === undefined ||
          expectedMax === undefined ||
          actualBound === undefined ||
          actualMax === undefined
        ) {
          throw new Error("missing bound coordinate");
        }
        expect(Math.abs(actualBound - expectedBound), `${name} bounds[${i}]`).toBeLessThanOrEqual(
          COORDINATE_TOLERANCE,
        );
        expect(Math.abs(actualMax - expectedMax), `${name} maxBounds[${i}]`).toBeLessThanOrEqual(
          COORDINATE_TOLERANCE,
        );
      }
      expectCubicsClose(actual.cubics, expected.cubics, `${name} cubics`);
    },
  );

  it.each(reference.morphs.map((morph, index) => [index, morph] as const))(
    "matches the Kotlin graphics-shapes 1.1.0 reference for morph %i (%s -> %s)",
    (_index, morph) => {
      const shapes = createMaterialShapes();
      const actual = new Morph(shapes[morph.from], shapes[morph.to]);
      for (const sample of morph.samples) {
        const cubics = actual.asCubics(sample.t);
        expectCubicsClose(cubics, sample.cubics, `${morph.from}->${morph.to} t=${sample.t}`);
        const first = cubics[0];
        const last = cubics[cubics.length - 1];
        if (first === undefined || last === undefined) {
          throw new Error("morph produced no cubics");
        }
        // The outline must be closed for every sampled progress.
        expect(last.anchor1X).toBeCloseTo(first.anchor0X, 6);
        expect(last.anchor1Y).toBeCloseTo(first.anchor0Y, 6);
      }
    },
  );

  it("forEachCubic yields the same matched segments without closing the path", () => {
    const shapes = createMaterialShapes();
    const morph = new Morph(shapes.softBurst, shapes.cookie9);
    const reusing = new Cubic(0, 0, 0, 0, 0, 0, 0, 0);
    const sampled: Cubic[] = [];
    morph.forEachCubic(0.37, reusing, (cubic) => {
      sampled.push(
        new Cubic(
          cubic.anchor0X,
          cubic.anchor0Y,
          cubic.control0X,
          cubic.control0Y,
          cubic.control1X,
          cubic.control1Y,
          cubic.anchor1X,
          cubic.anchor1Y,
        ),
      );
    });
    const closed = morph.asCubics(0.37);
    expect(sampled).toHaveLength(morph.matchCount);
    expect(closed).toHaveLength(morph.matchCount);
    // Every segment except the final closing anchor matches asCubics.
    for (let i = 0; i < sampled.length - 1; i++) {
      const left = sampled[i];
      const right = closed[i];
      if (left === undefined || right === undefined) {
        throw new Error("missing segment");
      }
      expect(cubicValues(left)).toEqual(cubicValues(right));
    }
    const lastSampled = sampled[sampled.length - 1];
    const lastClosed = closed[closed.length - 1];
    const firstClosed = closed[0];
    if (lastSampled === undefined || lastClosed === undefined || firstClosed === undefined) {
      throw new Error("missing closing segment");
    }
    expect(lastClosed.anchor0X).toBe(lastSampled.anchor0X);
    expect(lastClosed.anchor1X).toBe(firstClosed.anchor0X);
  });

  it("morph bounds cover both source shapes", () => {
    const shapes = createMaterialShapes();
    const morph = new Morph(shapes.pentagon, shapes.pill);
    const bounds = morph.calculateBounds(true);
    const start = shapes.pentagon.calculateBounds(true);
    const end = shapes.pill.calculateBounds(true);
    expect(bounds[0]).toBeLessThanOrEqual(Math.min(start[0], end[0]));
    expect(bounds[1]).toBeLessThanOrEqual(Math.min(start[1], end[1]));
    expect(bounds[2]).toBeGreaterThanOrEqual(Math.max(start[2], end[2]));
    expect(bounds[3]).toBeGreaterThanOrEqual(Math.max(start[3], end[3]));
  });
});

describe("RoundedPolygon constructors", () => {
  it("rejects invalid vertex input", () => {
    expect(() => RoundedPolygon.fromVertices([0, 0, 1, 0])).toThrow(/at least 3 vertices/);
    expect(() => RoundedPolygon.fromVertices([0, 0, 1, 0, 0, 1, 1])).toThrow(/even size/);
    expect(() =>
      RoundedPolygon.fromVertices([0, 0, 1, 0, 0, 1], {
        perVertexRounding: [cornerRounding(0.1)],
      }),
    ).toThrow(/same size/);
  });

  it("builds a circle with the requested center and bounds", () => {
    const shape = circle(10, 1, 3, -2);
    expect(shape.centerX).toBe(3);
    expect(shape.centerY).toBe(-2);
    // Approximate bounds include control points of the arc approximation, which
    // can sit slightly outside the true circle; exact bounds are much tighter.
    const bounds = shape.calculateBounds(true);
    expect(Math.abs((bounds[0] ?? 0) - 2)).toBeLessThan(0.02);
    expect(Math.abs((bounds[1] ?? 0) + 3)).toBeLessThan(0.02);
    expect(Math.abs((bounds[2] ?? 0) - 4)).toBeLessThan(0.02);
    expect(Math.abs((bounds[3] ?? 0) + 1)).toBeLessThan(0.02);
    const exact = shape.calculateBounds(false);
    expect(exact[0]).toBeCloseTo(2, 2);
    expect(exact[1]).toBeCloseTo(-3, 2);
    expect(exact[2]).toBeCloseTo(4, 2);
    expect(exact[3]).toBeCloseTo(-1, 2);
  });

  it("builds rounded rectangles, stars and pills with the expected symmetry", () => {
    const rounded = rectangle(2, 1, cornerRounding(0.2), undefined, 1, 1);
    expect(rounded.features).toHaveLength(8);
    expect(rounded.features.filter((feature) => feature.isConvexCorner)).toHaveLength(4);
    const roundedBounds = rounded.calculateBounds(true);
    expect(roundedBounds[0]).toBeCloseTo(0, 2);
    expect(roundedBounds[2]).toBeCloseTo(2, 2);

    const starShape = star(5, { radius: 1, innerRadius: 0.5, rounding: cornerRounding(0.1) });
    // 5 outer corners on a 5-point star with 10 vertices: 5 convex + 5 concave.
    expect(starShape.features.filter((feature) => feature.isConvexCorner)).toHaveLength(5);
    expect(starShape.features.filter((feature) => feature.isConcaveCorner)).toHaveLength(5);

    expect(() => star(5, { radius: 1, innerRadius: 1 })).toThrow(/less than radius/);
    expect(() => pill(0, 1)).toThrow(/positive width and height/);
    expect(pill(2, 1).calculateBounds(true)[3]).toBeCloseTo(0.5, 3);
  });
});

describe("DoubleMapper and progress helpers", () => {
  it("interpolates within a segment and wraps at 1", () => {
    const mapper = new DoubleMapper([
      [0.2, 0.5],
      [0.4, 0.6],
    ]);
    expect(mapper.map(0.3)).toBeCloseTo(0.55, 6);
    expect(mapper.map(0.21)).toBeCloseTo(0.505, 6);
    expect(mapper.mapBack(0.55)).toBeCloseTo(0.3, 6);
    // Wrapping segment: x goes 0.4 -> 1.2 (mod 1 = 0.2), y goes 0.6 -> 1.5 (mod 1 = 0.5).
    // At x = 0.7 the position is (0.7 - 0.4) / 0.8 = 0.375, so y = 0.6 + 0.9 * 0.375.
    expect(mapper.map(0.7)).toBeCloseTo(0.9375, 6);
  });

  it("maps the identity diagonal to itself", () => {
    const mapper = new DoubleMapper([
      [0, 0],
      [0.5, 0.5],
    ]);
    for (let i = 0; i < 10; i++) {
      const x = i / 10;
      expect(mapper.map(x)).toBeCloseTo(x, 6);
      expect(mapper.mapBack(x)).toBeCloseTo(x, 6);
    }
    // Progress 1 is the same point as 0 after wrapping.
    expect(mapper.map(1)).toBe(0);
    expect(linearMap([0, 0.5], [0, 0.5], 0.25)).toBeCloseTo(0.25, 6);
  });

  it("computes wrap-aware progress distance and range membership", () => {
    expect(progressDistance(0.99, 0.01)).toBeCloseTo(0.02, 6);
    expect(progressInRange(0.1, 0.7, 0.2)).toBe(true);
    expect(progressInRange(0.5, 0.7, 0.2)).toBe(false);
    expect(progressInRange(0.5, 0.2, 0.7)).toBe(true);
  });

  it("rejects mappings that repeat or wrap progress values", () => {
    expect(() => new DoubleMapper([[0.1, 0.2]])).toThrow(/repeats a value/);
    expect(
      () =>
        new DoubleMapper([
          [0.5, 0.5],
          [0.0, 0.0],
          [0.7, 0.7],
        ]),
    ).toThrow(/wraps more than once/);
    expect(() => new DoubleMapper([[-0.1, 0.2]])).toThrow(/outside of range/);
  });
});

describe("cubicsToSvgPath", () => {
  it("serializes a mapped straight line as a closed cubic path", () => {
    const line = Cubic.straightLine(0, 0, 1, 0);
    const path = cubicsToSvgPath([line], (x, y) => ({ x: 10 + x * 100, y: 20 + y * 50 }), 1);
    expect(path).toBe("M10.0 20.0C43.3 20.0 76.7 20.0 110.0 20.0Z");
  });

  it("returns an empty string for an empty cubic list", () => {
    expect(cubicsToSvgPath([])).toBe("");
  });
});
