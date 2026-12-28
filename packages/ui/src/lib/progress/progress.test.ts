import { describe, expect, it } from "vitest";

import {
  FramePacer,
  FALLBACK_FPS,
  FULL_FPS,
  RECOVERY_FRAME_THRESHOLD_MS,
  SLOW_FRAME_THRESHOLD_MS,
} from "../internal/framePacer.js";
import { waveBandPath, wavyArcBandPath } from "./geometry.js";
import {
  HALF_TURN_MS,
  MORPH_COUNT,
  MORPH_CYCLE_MS,
  determinatePhase,
  loaderPhase,
  smoothstep,
} from "./schedule.js";

const number = "-?\\d+(?:\\.\\d+)?";
const pair = `${number} ${number}`;
const segment = `(?:C(?:${pair} ){2}${pair}|L${pair})`;
const finitePath = new RegExp(`^M${pair}(?:${segment})+Z$`);

describe("waveBandPath", () => {
  const band = { width: 120, height: 32, amplitude: 5, wavelength: 24, thickness: 6, phase: 0 };

  it("returns an empty path when the band has no area or wavelength", () => {
    expect(waveBandPath({ ...band, width: 0 })).toBe("");
    expect(waveBandPath({ ...band, thickness: 0 })).toBe("");
    expect(waveBandPath({ ...band, wavelength: 0 })).toBe("");
  });

  it("produces a closed cubic outline starting at the top-left edge of the wave", () => {
    const path = waveBandPath(band);
    expect(path).toMatch(finitePath);
    expect(path.startsWith("M0 ")).toBe(true);
    expect(path.endsWith("Z")).toBe(true);
    expect(path).not.toContain("NaN");
  });

  it("is deterministic and reacts to phase", () => {
    expect(waveBandPath(band)).toBe(waveBandPath(band));
    expect(waveBandPath({ ...band, phase: 6 })).not.toBe(waveBandPath(band));
  });

  it("centers the wave vertically and keeps the outline within amplitude + half thickness", () => {
    const path = waveBandPath({ ...band, width: 24, amplitude: 4, thickness: 4 });
    const ys = Array.from(path.matchAll(/-?\d+(?:\.\d+)?/g)).map((match, index) =>
      index % 2 === 1 && match[0] !== undefined ? Number(match[0]) : Number.NaN,
    );
    const coordinates = ys.filter((value) => !Number.isNaN(value));
    const top = Math.min(...coordinates);
    const bottom = Math.max(...coordinates);
    expect(top).toBeGreaterThanOrEqual(band.height / 2 - 6 - 0.05);
    expect(bottom).toBeLessThanOrEqual(band.height / 2 + 6 + 0.05);
  });
});

describe("wavyArcBandPath", () => {
  const arc = {
    radius: 17,
    amplitude: 1.5,
    waves: 8,
    thickness: 3.2,
    startAngle: 0,
    sweep: Math.PI,
  };

  it("returns an empty path for zero or negative sweep", () => {
    expect(wavyArcBandPath({ ...arc, sweep: 0 }, 24)).toBe("");
    expect(wavyArcBandPath({ ...arc, sweep: -1 }, 24)).toBe("");
  });

  it("draws a closed band for a partial arc and a full ring", () => {
    const half = wavyArcBandPath(arc, 24);
    const full = wavyArcBandPath({ ...arc, sweep: Math.PI * 2 }, 24);
    expect(half.startsWith("M")).toBe(true);
    expect(half.endsWith("Z")).toBe(true);
    expect(half).not.toContain("NaN");
    expect(full.length).toBeGreaterThan(half.length);
    expect(full).not.toContain("NaN");
  });

  it("scales segment count with sweep and keeps coordinates inside the 48-unit viewBox", () => {
    const small = wavyArcBandPath({ ...arc, sweep: Math.PI / 8 }, 24);
    const large = wavyArcBandPath({ ...arc, sweep: Math.PI }, 24);
    expect(small.length).toBeLessThan(large.length);
    const numbers = (large.match(/-?\d+(?:\.\d+)?/g) ?? []).map(Number);
    for (const value of numbers) {
      expect(value).toBeGreaterThanOrEqual(0);
      expect(value).toBeLessThanOrEqual(48);
    }
  });
});

describe("loader schedule", () => {
  it("starts at the first morph with no rotation", () => {
    expect(loaderPhase(0)).toEqual({ morphIndex: 0, t: 0, rotationDeg: 0 });
  });

  it("distributes morphs evenly across the cycle with smoothstep easing and loops", () => {
    const halfMorph = loaderPhase(MORPH_CYCLE_MS / MORPH_COUNT / 2);
    expect(halfMorph.morphIndex).toBe(0);
    expect(halfMorph.t).toBeCloseTo(0.5, 6);
    expect(loaderPhase(MORPH_CYCLE_MS / MORPH_COUNT).morphIndex).toBe(1);
    expect(loaderPhase(MORPH_CYCLE_MS).morphIndex).toBe(0);
    expect(loaderPhase(MORPH_CYCLE_MS).t).toBe(0);
    expect(loaderPhase(MORPH_CYCLE_MS * 2 + 10).morphIndex).toBe(loaderPhase(10).morphIndex);
  });

  it("wraps negative elapsed times without a morph discontinuity", () => {
    const negative = loaderPhase(-10);
    const wrapped = loaderPhase(MORPH_CYCLE_MS - 10);
    expect(negative.morphIndex).toBe(wrapped.morphIndex);
    expect(negative.t).toBeCloseTo(wrapped.t, 9);
    const normalized = ((negative.rotationDeg % 360) + 360) % 360;
    expect(normalized).toBeGreaterThan(0);
    expect(normalized).toBeLessThan(1);
  });

  it("rotates half a turn over the reference duration", () => {
    const phase = loaderPhase(HALF_TURN_MS);
    expect(((phase.rotationDeg % 360) + 360) % 360).toBeCloseTo(180, 6);
  });

  it("clamps smoothstep outside [0, 1]", () => {
    expect(smoothstep(-1)).toBe(0);
    expect(smoothstep(0.25)).toBeCloseTo(0.15625, 6);
    expect(smoothstep(0.5)).toBe(0.5);
    expect(smoothstep(2)).toBe(1);
  });
});

describe("determinatePhase", () => {
  it("maps progress linearly from the first to the final shape without rotating", () => {
    expect(determinatePhase(0, 1)).toEqual({ morphIndex: 0, t: 0, rotationDeg: 0 });
    expect(determinatePhase(50, 1).t).toBeCloseTo(0.5, 6);
    expect(determinatePhase(100, 1)).toEqual({ morphIndex: 0, t: 1, rotationDeg: 0 });
  });

  it("clamps out-of-range values and supports multiple morphs", () => {
    expect(determinatePhase(-20, 1).t).toBe(0);
    expect(determinatePhase(400, 1).t).toBe(1);
    const eighth = determinatePhase(12.5, 2);
    expect(eighth.morphIndex).toBe(0);
    expect(eighth.t).toBeCloseTo(0.15625, 6);
    const quarter = determinatePhase(25, 2);
    expect(quarter.morphIndex).toBe(0);
    expect(quarter.t).toBeCloseTo(0.5, 6);
    expect(determinatePhase(100, 2).morphIndex).toBe(1);
    expect(determinatePhase(100, 2).t).toBe(1);
  });
});

describe("FramePacer", () => {
  it("starts at 60 fps and spreads renders by the active interval", () => {
    const pacer = new FramePacer();
    expect(pacer.fps).toBe(FULL_FPS);
    expect(pacer.throttled).toBe(false);
    expect(pacer.shouldRender(1000)).toBe(true);
    expect(pacer.shouldRender(1012)).toBe(false);
    expect(pacer.shouldRender(1016)).toBe(true);
  });

  it("ignores invalid frame deltas and waits for enough samples before throttling", () => {
    const pacer = new FramePacer();
    pacer.observeFrame(0);
    pacer.observeFrame(Number.NaN);
    pacer.observeFrame(-5);
    for (let index = 0; index < 5; index++) {
      pacer.observeFrame(SLOW_FRAME_THRESHOLD_MS + 10);
    }
    expect(pacer.fps).toBe(FULL_FPS);
    pacer.observeFrame(SLOW_FRAME_THRESHOLD_MS + 10);
    expect(pacer.fps).toBe(FALLBACK_FPS);
    expect(pacer.throttled).toBe(true);
  });

  it("drops to 30 fps rendering when frames stay slow, then recovers when fast", () => {
    const pacer = new FramePacer(12);
    for (let index = 0; index < 8; index++) {
      pacer.observeFrame(28);
    }
    expect(pacer.fps).toBe(FALLBACK_FPS);
    expect(pacer.shouldRender(2000)).toBe(true);
    expect(pacer.shouldRender(2020)).toBe(false);
    expect(pacer.shouldRender(2033)).toBe(true);

    for (let index = 0; index < 10; index++) {
      pacer.observeFrame(10);
    }
    expect(pacer.fps).toBe(FULL_FPS);
    expect(RECOVERY_FRAME_THRESHOLD_MS).toBeLessThan(SLOW_FRAME_THRESHOLD_MS);
  });

  it("resets to 60 fps with fresh timing", () => {
    const pacer = new FramePacer();
    for (let index = 0; index < 8; index++) {
      pacer.observeFrame(30);
    }
    expect(pacer.fps).toBe(FALLBACK_FPS);
    pacer.reset();
    expect(pacer.fps).toBe(FULL_FPS);
    expect(pacer.shouldRender(0)).toBe(true);
    expect(pacer.shouldRender(1)).toBe(false);
  });

  it("treats a steady 60 Hz cadence as full rate", () => {
    const pacer = new FramePacer();
    for (let index = 0; index < 40; index++) {
      pacer.observeFrame(16.67);
    }
    expect(pacer.fps).toBe(FULL_FPS);
  });
});
