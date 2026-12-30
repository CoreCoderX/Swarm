// Display formatting for torrent sizes, speeds, durations, and timestamps.
// Rust computes every value; these helpers only render them for the active
// locale using `Intl` and the message catalog.

import { formatNumber, i18n, t } from "./i18n/index.svelte.ts";

const BYTE_UNITS = [
  { threshold: 1024 ** 4, key: "unit.tib" },
  { threshold: 1024 ** 3, key: "unit.gib" },
  { threshold: 1024 ** 2, key: "unit.mib" },
  { threshold: 1024, key: "unit.kib" },
] as const;

/** Formats a byte count with binary units (B, KiB, MiB, GiB, TiB). */
export function formatBytes(value: number): string {
  const safe = Number.isFinite(value) && value > 0 ? value : 0;
  for (const unit of BYTE_UNITS) {
    if (safe >= unit.threshold) {
      const scaled = formatNumber(safe / unit.threshold, { maximumFractionDigits: 1 });
      return t(unit.key, { value: scaled });
    }
  }
  return t("unit.bytes", { value: formatNumber(Math.round(safe)) });
}

/** Formats a transfer rate in bytes per second. */
export function formatSpeed(bytesPerSecond: number): string {
  return t("unit.perSecond", { speed: formatBytes(bytesPerSecond) });
}

/** Formats a duration in seconds using up to two leading units. */
export function formatDuration(totalSeconds: number): string {
  const whole = Number.isFinite(totalSeconds) ? Math.max(0, Math.round(totalSeconds)) : 0;
  if (whole < 60) {
    return t("unit.seconds", { value: formatNumber(whole) });
  }
  const days = Math.floor(whole / 86_400);
  const hours = Math.floor((whole % 86_400) / 3_600);
  const minutes = Math.floor((whole % 3_600) / 60);
  const seconds = whole % 60;
  const parts: string[] = [];
  if (days > 0) {
    parts.push(t("unit.days", { value: formatNumber(days) }));
    if (hours > 0) {
      parts.push(t("unit.hours", { value: formatNumber(hours) }));
    }
  } else if (hours > 0) {
    parts.push(t("unit.hours", { value: formatNumber(hours) }));
    if (minutes > 0) {
      parts.push(t("unit.minutes", { value: formatNumber(minutes) }));
    }
  } else {
    parts.push(t("unit.minutes", { value: formatNumber(minutes) }));
    if (seconds > 0) {
      parts.push(t("unit.seconds", { value: formatNumber(seconds) }));
    }
  }
  return parts.join(" ");
}

/** Formats an estimated remaining time; missing values render as unavailable. */
export function formatEta(seconds: number | null | undefined): string {
  if (seconds === null || seconds === undefined || !Number.isFinite(seconds)) {
    return t("common.notAvailable");
  }
  return formatDuration(seconds);
}

/** Formats a percentage in `[0, 100]` with at most one decimal. */
export function formatPercent(progress: number | null | undefined): string {
  const safe =
    progress === null || progress === undefined || !Number.isFinite(progress) ? 0 : progress;
  const clamped = Math.min(100, Math.max(0, safe));
  return t("unit.percent", { value: formatNumber(clamped, { maximumFractionDigits: 1 }) });
}

/** Formats a ratio with two decimals; missing ratios render as an em dash. */
export function formatRatio(ratio: number | null | undefined): string {
  if (ratio === null || ratio === undefined || !Number.isFinite(ratio)) {
    return "\u2014";
  }
  return formatNumber(ratio, { minimumFractionDigits: 2, maximumFractionDigits: 2 });
}

/** Formats an epoch-millisecond timestamp for the active locale. */
export function formatTimestamp(epochMs: number): string {
  if (!Number.isFinite(epochMs) || epochMs <= 0) {
    return t("common.notAvailable");
  }
  return new Intl.DateTimeFormat(i18n.locale, {
    dateStyle: "medium",
    timeStyle: "short",
  }).format(new Date(epochMs));
}

/** Formats a KiB/s input value from bytes per second, rounding to whole KiB. */
export function bpsToKib(bps: number): number {
  return Math.max(0, Math.round(bps / 1024));
}

/** Converts a KiB/s input value to bytes per second. */
export function kibToBps(kib: number): number {
  return Math.max(0, Math.round(kib)) * 1024;
}

/** Formats an hour and minute value as zero-padded `HH:MM`. */
export function formatMinutesOfDay(minutes: number): string {
  const clamped = Math.min(1439, Math.max(0, Math.round(minutes)));
  const hours = Math.floor(clamped / 60);
  const rest = clamped % 60;
  return `${String(hours).padStart(2, "0")}:${String(rest).padStart(2, "0")}`;
}

/** Formats a playback position or duration in milliseconds as `M:SS` or `H:MM:SS`. */
export function formatPlaybackTime(ms: number): string {
  if (!Number.isFinite(ms) || ms < 0) {
    return "0:00";
  }
  const totalSeconds = Math.floor(ms / 1000);
  const hours = Math.floor(totalSeconds / 3600);
  const minutes = Math.floor((totalSeconds % 3600) / 60);
  const seconds = totalSeconds % 60;
  const paddedSeconds = String(seconds).padStart(2, "0");
  if (hours > 0) {
    return `${String(hours)}:${String(minutes).padStart(2, "0")}:${paddedSeconds}`;
  }
  return `${String(minutes)}:${paddedSeconds}`;
}

/**
 * Parses `HH:MM` (24-hour) into minutes since midnight.
 * Returns `null` when the text is not a valid time.
 */
export function parseMinutesOfDay(text: string): number | null {
  const match = /^(\d{1,2}):(\d{2})$/.exec(text.trim());
  if (match === null) {
    return null;
  }
  const hours = Number(match[1]);
  const minutes = Number(match[2]);
  if (!Number.isInteger(hours) || !Number.isInteger(minutes)) {
    return null;
  }
  if (hours < 0 || hours > 23 || minutes < 0 || minutes > 59) {
    return null;
  }
  return hours * 60 + minutes;
}
