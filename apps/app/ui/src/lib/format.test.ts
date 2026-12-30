import { describe, expect, test } from "vitest";

import {
  bpsToKib,
  formatBytes,
  formatDuration,
  formatEta,
  formatMinutesOfDay,
  formatPercent,
  formatPlaybackTime,
  formatRatio,
  formatSpeed,
  formatTimestamp,
  kibToBps,
  parseMinutesOfDay,
} from "./format";

describe("display formatting", () => {
  test("formats byte counts with binary units", () => {
    expect(formatBytes(0)).toBe("0 B");
    expect(formatBytes(1023)).toBe("1,023 B");
    expect(formatBytes(1024)).toBe("1 KiB");
    expect(formatBytes(1536)).toBe("1.5 KiB");
    expect(formatBytes(1024 ** 2)).toBe("1 MiB");
    expect(formatBytes(1.5 * 1024 ** 3)).toBe("1.5 GiB");
    expect(formatBytes(-5)).toBe("0 B");
  });

  test("formats transfer speeds as bytes per second", () => {
    expect(formatSpeed(0)).toBe("0 B/s");
    expect(formatSpeed(2 * 1024 ** 2)).toBe("2 MiB/s");
    expect(formatSpeed(512)).toBe("512 B/s");
  });

  test("formats durations with up to two leading units", () => {
    expect(formatDuration(0)).toBe("0 s");
    expect(formatDuration(59)).toBe("59 s");
    expect(formatDuration(60)).toBe("1 min");
    expect(formatDuration(90)).toBe("1 min 30 s");
    expect(formatDuration(3660)).toBe("1 h 1 min");
    expect(formatDuration(90_061)).toBe("1 d 1 h");
  });

  test("formats missing ETAs and ratios safely", () => {
    expect(formatEta(null)).toBe("Not available");
    expect(formatEta(undefined)).toBe("Not available");
    expect(formatEta(Number.NaN)).toBe("Not available");
    expect(formatEta(75)).toBe("1 min 15 s");
    expect(formatRatio(null)).toBe("\u2014");
    expect(formatRatio(0.456)).toBe("0.46");
    expect(formatRatio(2)).toBe("2.00");
  });

  test("clamps percentages into range", () => {
    expect(formatPercent(0)).toBe("0%");
    expect(formatPercent(42.55)).toBe("42.6%");
    expect(formatPercent(120)).toBe("100%");
    expect(formatPercent(-4)).toBe("0%");
    expect(formatPercent(null)).toBe("0%");
  });

  test("round-trips KiB/s limits and rejects invalid input", () => {
    expect(bpsToKib(0)).toBe(0);
    expect(bpsToKib(1536)).toBe(2);
    expect(kibToBps(0)).toBe(0);
    expect(kibToBps(2)).toBe(2048);
    expect(kibToBps(-3)).toBe(0);
    expect(kibToBps(1.6)).toBe(2048);
    expect(formatBytes(Number.NaN)).toBe("0 B");
  });

  test("formats timestamps for valid epochs and falls back otherwise", () => {
    expect(formatTimestamp(0)).toBe("Not available");
    expect(formatTimestamp(Number.NaN)).toBe("Not available");
    expect(formatTimestamp(1_704_092_400_000)).toMatch(/2024/u);
  });

  test("formats and parses 24-hour times", () => {
    expect(formatMinutesOfDay(0)).toBe("00:00");
    expect(formatMinutesOfDay(65)).toBe("01:05");
    expect(formatMinutesOfDay(1439)).toBe("23:59");
    expect(formatMinutesOfDay(2000)).toBe("23:59");
    expect(parseMinutesOfDay("7:05")).toBe(425);
    expect(parseMinutesOfDay(" 00:00 ")).toBe(0);
    expect(parseMinutesOfDay("23:59")).toBe(1439);
    expect(parseMinutesOfDay("24:00")).toBeNull();
    expect(parseMinutesOfDay("12:60")).toBeNull();
    expect(parseMinutesOfDay("noon")).toBeNull();
  });

  test("formats playback positions and durations", () => {
    expect(formatPlaybackTime(0)).toBe("0:00");
    expect(formatPlaybackTime(59_999)).toBe("0:59");
    expect(formatPlaybackTime(60_000)).toBe("1:00");
    expect(formatPlaybackTime(3_599_000)).toBe("59:59");
    expect(formatPlaybackTime(3_600_000)).toBe("1:00:00");
    expect(formatPlaybackTime(3_661_000)).toBe("1:01:01");
    expect(formatPlaybackTime(36_000_000)).toBe("10:00:00");
    expect(formatPlaybackTime(-1)).toBe("0:00");
    expect(formatPlaybackTime(Number.NaN)).toBe("0:00");
    expect(formatPlaybackTime(Number.POSITIVE_INFINITY)).toBe("0:00");
  });
});
