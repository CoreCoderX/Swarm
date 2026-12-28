import { describe, expect, it } from "vitest";

import {
  FramePacer,
  FALLBACK_FPS,
  FULL_FPS,
  RECOVERY_FRAME_THRESHOLD_MS,
  SLOW_FRAME_THRESHOLD_MS,
} from "../internal/framePacer.js";
import {
  circularWaveLength,
  circularWavePath,
  linearWaveLength,
  linearWavePath,
} from "./geometry.js";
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
const openPath = new RegExp(`^M${pair}(?:L${pair})+$`);

function coordinates(path: string): number[] {
  return (path.match(/-?\d+(?:\.\d+)?/g) ?? []).map(Number);
}

function oddNumbers(path: string): number[] {
  return coordinates(path).filter((_, index) => index % 2 === 1);
}

describe("linearWavePath", () => {
  const wave = { start: 2, end: 202, centerY: 5, amplitude: 3, wavelength: 40 };

  it("returns an empty path when the range or wavelength has no extent", () => {
    expect(linearWavePath({ ...wave, end: 2 })).toBe("");
    expect(linearWavePath({ ...wave, end: 1 })).toBe("");
    expect(linearWavePath({ ...wave, wavelength: 0 })).toBe("");
  });

  it("draws a flat centre line when amplitude is zero", () => {
    const flat = linearWavePath({ ...wave, amplitude: 0 });
    expect(flat).toMatch(openPath);
    expect(flat).toBe("M2.00 5.00L202.00 5.00");
  });

  it("produces a deterministic open sine path that starts and ends on the centre line", () => {
    const path = linearWavePath(wave);
    expect(path).toMatch(openPath);
    expect(path).not.toContain("NaN");
    expect(linearWavePath(wave)).toBe(path);
    expect(linearWavePath({ ...wave, phase: 10 })).not.toBe(path);
    const ys = oddNumbers(path);
    expect(ys[0]).toBeCloseTo(wave.centerY, 2);
    expect(ys[ys.length - 1]).toBeCloseTo(wave.centerY, 2);
    expect(Math.min(...ys)).toBeGreaterThanOrEqual(wave.centerY - wave.amplitude - 0.01);
    expect(Math.max(...ys)).toBeLessThanOrEqual(wave.centerY + wave.amplitude + 0.01);
  });

  it("keeps the wavelength fixed in user units regardless of range", () => {
    const short = linearWavePath({ ...wave, end: 82 });
    const long = linearWavePath({ ...wave, end: 202 });
    expect(long.length).toBeGreaterThan(short.length);
    const shortYs = oddNumbers(short).slice(0, 11);
    const longYs = oddNumbers(long).slice(0, 11);
    expect(longYs).toEqual(shortYs);
  });
});

describe("linearWaveLength", () => {
  const wave = { start: 0, end: 200, centerY: 5, amplitude: 3, wavelength: 20 };

  it("returns zero for degenerate ranges", () => {
    expect(linearWaveLength({ ...wave, end: 0 })).toBe(0);
    expect(linearWaveLength({ ...wave, wavelength: 0 })).toBe(0);
  });

  it("matches the straight length when flat and exceeds it for a wave", () => {
    expect(linearWaveLength({ ...wave, amplitude: 0 })).toBe(200);
    const wavy = linearWaveLength(wave);
    expect(wavy).toBeGreaterThan(200);
    expect(wavy).toBeLessThan(200 * 1.35);
  });
});

describe("circularWavePath", () => {
  const ring = { radius: 20, amplitude: 1.6, waves: 8, startAngle: 0, sweep: Math.PI * 2 };

  it("returns an empty path for zero radius or sweep", () => {
    expect(circularWavePath({ ...ring, radius: 0 }, 24, 24)).toBe("");
    expect(circularWavePath({ ...ring, sweep: 0 }, 24, 24)).toBe("");
  });

  it("starts at 12 o'clock on the nominal radius and stays inside the 48-unit viewBox", () => {
    const path = circularWavePath(ring, 24, 24);
    expect(path).toMatch(openPath);
    expect(path).not.toContain("NaN");
    expect(path).toMatch(/^M24(?:\.0+)? 4(?:\.0+)?L/);
    for (const value of coordinates(path)) {
      expect(value).toBeGreaterThanOrEqual(0);
      expect(value).toBeLessThanOrEqual(48);
    }
  });

  it("draws a flat circle arc when amplitude is zero", () => {
    const flat = circularWavePath({ ...ring, amplitude: 0, sweep: Math.PI / 2 }, 24, 24);
    expect(flat).toMatch(openPath);
    const last = coordinates(flat).slice(-2);
    expect(last[0]).toBeCloseTo(44, 2);
    expect(last[1]).toBeCloseTo(24, 2);
  });

  it("grows with sweep and reacts to phase", () => {
    const small = circularWavePath({ ...ring, sweep: Math.PI / 8 }, 24, 24);
    const full = circularWavePath(ring, 24, 24);
    expect(full.length).toBeGreaterThan(small.length);
    expect(circularWavePath({ ...ring, phase: 1 }, 24, 24)).not.toBe(full);
  });
});

describe("circularWaveLength", () => {
  const ring = { radius: 20, amplitude: 1.6, waves: 8, startAngle: 0, sweep: Math.PI * 2 };

  it("returns zero for degenerate rings and matches the flat arc length", () => {
    expect(circularWaveLength({ ...ring, radius: 0 })).toBe(0);
    expect(circularWaveLength({ ...ring, sweep: 0 })).toBe(0);
    expect(circularWaveLength({ ...ring, amplitude: 0 })).toBeCloseTo(2 * Math.PI * 20, 6);
    expect(circularWaveLength({ ...ring, sweep: Math.PI, amplitude: 0 })).toBeCloseTo(
      Math.PI * 20,
      6,
    );
  });

  it("is slightly longer than the flat ring for a wavy ring", () => {
    const wavy = circularWaveLength(ring);
    const flat = 2 * Math.PI * 20;
    expect(wavy).toBeGreaterThan(flat);
    // A 1.6px radial wave over 8 cycles at radius 20 lengthens the ring by ~9.5%.
    expect(wavy).toBeLessThan(flat * 1.15);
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
