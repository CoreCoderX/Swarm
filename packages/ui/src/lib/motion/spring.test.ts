import { describe, expect, test } from "vitest";

import {
  SPRING_CURVES,
  SPRING_SPECS,
  springCurve,
  springPosition,
  springSettleMs,
} from "./index.js";

describe("spring motion tokens", () => {
  test("cover expressive spatial and effects springs", () => {
    expect(Object.keys(SPRING_SPECS)).toEqual([
      "spatialFast",
      "spatialDefault",
      "spatialSlow",
      "effectsFast",
      "effectsDefault",
      "effectsSlow",
    ]);
    expect(SPRING_SPECS.spatialDefault).toEqual({ dampingRatio: 0.8, stiffness: 380 });
    expect(SPRING_SPECS.effectsDefault).toEqual({ dampingRatio: 1, stiffness: 1600 });
  });

  test("critically damped springs approach 1 monotonically without overshoot", () => {
    const spec = SPRING_SPECS.effectsDefault;
    let previous = 0;
    for (let ms = 0; ms <= 600; ms += 10) {
      const value = springPosition(spec, ms);
      expect(value).toBeGreaterThanOrEqual(previous - 1e-9);
      expect(value).toBeLessThanOrEqual(1 + 1e-9);
      previous = value;
    }
  });

  test("underdamped expressive springs overshoot then settle", () => {
    const curve = springCurve(SPRING_SPECS.spatialDefault);
    const peak = Math.max(...curve.samples);
    expect(peak).toBeGreaterThan(1.01);
    expect(peak).toBeLessThan(1.25);
    expect(curve.samples[0]).toBe(0);
    expect(curve.samples.at(-1)).toBe(1);
    const finalError = Math.abs(springPosition(SPRING_SPECS.spatialDefault, curve.durationMs) - 1);
    expect(finalError).toBeLessThanOrEqual(0.0011);
  });

  test("settle time responds to stiffness and damping", () => {
    expect(springSettleMs(SPRING_SPECS.effectsFast)).toBeLessThan(
      springSettleMs(SPRING_SPECS.effectsSlow),
    );
    expect(springSettleMs(SPRING_SPECS.spatialFast)).toBeLessThan(
      springSettleMs(SPRING_SPECS.spatialSlow),
    );
  });

  test("generated CSS linear() curves match the spring source", () => {
    for (const [name, spec] of Object.entries(SPRING_SPECS)) {
      const curve = springCurve(spec);
      const generated = SPRING_CURVES[name as keyof typeof SPRING_CURVES];
      expect(generated.durationMs, name).toBe(curve.durationMs);
      expect(generated.easing, name).toBe(curve.easing);
      expect(generated.easing.startsWith("linear(0, ")).toBe(true);
      expect(generated.easing.endsWith(", 1)")).toBe(true);
      expect(generated.dampingRatio, name).toBe(spec.dampingRatio);
      expect(generated.stiffness, name).toBe(spec.stiffness);
    }
  });
});
