// Pure view helpers shared by the torrent screens and dialogs.
//
// Filtering, label/state wording, and text-input parsing live here so the
// Svelte components stay focused on layout and the helpers can be unit tested
// without a DOM. Rust remains the source of truth for validation; these
// helpers only shape user input into request DTOs.

import type { TableColumn } from "@swarm/ui";

import type { MessageKey } from "#lib/i18n/messages.ts";
import type { TorrentDto_Serialize } from "#lib/ipc/index.ts";

/** Lifecycle state filters offered above the list. */
export const TORRENT_STATE_FILTERS = [
  "downloading",
  "seeding",
  "paused",
  "queued",
  "failed",
  "checking",
] as const;

/** Per-file priority tiers mirrored from the engine. */
export type FilePriority = "skip" | "low" | "normal" | "high";

/** Priority tiers in selector order. */
export const FILE_PRIORITIES = ["skip", "low", "normal", "high"] as const;

/** Narrows a wire priority token to a known tier. */
export function isFilePriority(value: string): value is FilePriority {
  return value === "skip" || value === "low" || value === "normal" || value === "high";
}

/** Returns the catalog key for a priority tier token. */
export function filePriorityLabelKey(priority: string): MessageKey {
  switch (priority) {
    case "skip":
      return "filePriority.skip";
    case "low":
      return "filePriority.low";
    case "high":
      return "filePriority.high";
    default:
      return "filePriority.normal";
  }
}

/** Returns the catalog key for a tracker announce state token. */
export function trackerStateLabelKey(state: string): MessageKey {
  switch (state) {
    case "disabled":
      return "details.trackers.state.disabled";
    case "announcing":
      return "details.trackers.state.announcing";
    case "working":
      return "details.trackers.state.working";
    case "error":
      return "details.trackers.state.error";
    default:
      return "details.trackers.state.unknown";
  }
}

/** Returns the catalog key for a BEP 19 web-seed state token. */
export function webSeedStateLabelKey(state: string): MessageKey {
  switch (state) {
    case "idle":
      return "details.webSeed.state.idle";
    case "downloading":
      return "details.webSeed.state.downloading";
    case "backing_off":
      return "details.webSeed.state.backingOff";
    case "disabled":
      return "details.webSeed.state.disabled";
    default:
      return "details.webSeed.state.unknown";
  }
}

/** Mapped tracker status explanation, ready for `t(key, values)`. */
export interface TrackerStatusDetail {
  readonly key: MessageKey;
  readonly values?: Readonly<Record<string, string>>;
}

/**
 * Maps the backend's stable tracker status message tokens to catalog keys.
 * Unknown messages fall back to a generic sentence instead of showing raw text.
 */
export function trackerStatusDetail(
  message: string | null | undefined,
): TrackerStatusDetail | null {
  if (message === null || message === undefined || message.trim().length === 0) {
    return null;
  }
  const trimmed = message.trim();
  switch (trimmed) {
    case "disabled_for_proxy":
      return { key: "details.trackers.detail.disabledForProxy" };
    case "timeout":
      return { key: "details.trackers.detail.timeout" };
    case "dns_lookup_failed":
      return { key: "details.trackers.detail.dnsLookupFailed" };
    case "request_failed":
      return { key: "details.trackers.detail.requestFailed" };
    case "invalid_response":
      return { key: "details.trackers.detail.invalidResponse" };
    default:
      break;
  }
  const httpStatus = /^http_status_(\d{3})$/u.exec(trimmed);
  if (httpStatus?.[1] !== undefined) {
    return { key: "details.trackers.detail.httpStatus", values: { status: httpStatus[1] } };
  }
  if (trimmed.startsWith("tracker_failure:")) {
    const reason = trimmed.slice("tracker_failure:".length).trim();
    if (reason.length > 0) {
      return { key: "details.trackers.detail.trackerFailure", values: { reason } };
    }
  }
  return { key: "details.trackers.detail.failed" };
}

/** Counts pieces available from at least one peer and the highest peer count. */
export function pieceAvailabilityStats(availability: readonly number[]): {
  readonly available: number;
  readonly max: number;
} {
  let available = 0;
  let max = 0;
  for (const count of availability) {
    if (count > 0) {
      available += 1;
    }
    if (count > max) {
      max = count;
    }
  }
  return { available, max };
}

/** Returns the catalog key for a Rust lifecycle state token. */
export function stateLabelKey(state: string): MessageKey {
  switch (state) {
    case "queued":
      return "torrents.state.queued";
    case "checking":
      return "torrents.state.checking";
    case "downloading":
      return "torrents.state.downloading";
    case "seeding":
      return "torrents.state.seeding";
    case "paused":
      return "torrents.state.paused";
    case "failed":
      return "torrents.state.failed";
    default:
      return "torrents.state.unknown";
  }
}

/** Case-insensitive text match against name, info hash, and labels. */
export function matchesTorrentQuery(row: TorrentDto_Serialize, query: string): boolean {
  const needle = query.trim().toLowerCase();
  if (needle.length === 0) {
    return true;
  }
  if (row.name.toLowerCase().includes(needle)) {
    return true;
  }
  if (row.infoHash.toLowerCase().includes(needle)) {
    return true;
  }
  return row.labels.some((label) => label.toLowerCase().includes(needle));
}

/**
 * Applies the search text, state chip, and label chip to the queue rows while
 * preserving queue order.
 */
export function filterTorrents(
  rows: readonly TorrentDto_Serialize[],
  query: string,
  stateFilter: string | null,
  labelFilter: string | null,
): TorrentDto_Serialize[] {
  return rows.filter((row) => {
    if (stateFilter !== null && row.state !== stateFilter) {
      return false;
    }
    if (
      labelFilter !== null &&
      !row.labels.some((label) => label.toLowerCase() === labelFilter.toLowerCase())
    ) {
      return false;
    }
    return matchesTorrentQuery(row, query);
  });
}

/** Splits a tracker textarea into trimmed, non-empty lines. */
export function parseTrackerLines(text: string): string[] {
  return text
    .split(/\r?\n/u)
    .map((line) => line.trim())
    .filter((line) => line.length > 0);
}

/** Splits comma-separated labels, trimming empty entries and deduping case-insensitively. */
export function parseLabelList(text: string): string[] {
  const seen = new Set<string>();
  const labels: string[] = [];
  for (const part of text.split(",")) {
    const trimmed = part.trim();
    if (trimmed.length === 0) {
      continue;
    }
    const key = trimmed.toLowerCase();
    if (!seen.has(key)) {
      seen.add(key);
      labels.push(trimmed);
    }
  }
  return labels;
}

/** Parses an optional non-negative integer input (blank means absent). */
export function parseOptionalInteger(text: string): number | null | undefined {
  const trimmed = text.trim();
  if (trimmed.length === 0) {
    return null;
  }
  if (!/^\d+$/u.test(trimmed)) {
    return undefined;
  }
  const value = Number(trimmed);
  return Number.isSafeInteger(value) ? value : undefined;
}

/** Parses an optional non-negative finite number input (blank means absent). */
export function parseOptionalNumber(text: string): number | null | undefined {
  const trimmed = text.trim();
  if (trimmed.length === 0) {
    return null;
  }
  if (!/^(?:\d+(?:\.\d*)?|\.\d+)$/u.test(trimmed)) {
    return undefined;
  }
  const value = Number(trimmed);
  return Number.isFinite(value) ? value : undefined;
}

/** Sums lengths of the selected files. */
export function selectedBytes(
  files: readonly { readonly index: number; readonly length: number }[],
  selected: ReadonlySet<number>,
): number {
  let total = 0;
  for (const file of files) {
    if (selected.has(file.index)) {
      total += file.length;
    }
  }
  return total;
}

/** Returns selected indices in ascending order. */
export function sortedSelection(selected: ReadonlySet<number>): number[] {
  return [...selected].sort((left, right) => left - right);
}

/**
 * Infers an add-dialog source from dropped or pasted plain text.
 * Returns `null` when the text is neither a magnet link nor an HTTP(S) URL.
 */
export function classifyTorrentSource(
  text: string,
): { readonly mode: "magnet" | "url"; readonly source: string } | null {
  const trimmed = text.trim();
  if (trimmed.length === 0) {
    return null;
  }
  if (trimmed.toLowerCase().startsWith("magnet:")) {
    return { mode: "magnet", source: trimmed };
  }
  if (/^https?:\/\//iu.test(trimmed)) {
    return { mode: "url", source: trimmed };
  }
  return null;
}

/** Torrent selection actions shared by the wide toolbar and compact controls. */
export const TORRENT_ACTION_IDS = [
  "pause",
  "resume",
  "forceStart",
  "recheck",
  "details",
  "labels",
  "moveUp",
  "moveDown",
  "remove",
] as const;

export type TorrentActionId = (typeof TORRENT_ACTION_IDS)[number];

/** Actions that stay visible as buttons on compact layouts. */
export const COMPACT_PRIMARY_ACTIONS = ["pause", "resume", "details"] as const;

/** Secondary actions moved into the compact overflow menu, in display order. */
export const COMPACT_OVERFLOW_ACTIONS = [
  "forceStart",
  "recheck",
  "labels",
  "moveUp",
  "moveDown",
  "remove",
] as const;

export type CompactOverflowActionId = (typeof COMPACT_OVERFLOW_ACTIONS)[number];

const RESUME_DISABLED_STATES: readonly string[] = ["downloading", "seeding", "checking"];

/**
 * Whether a torrent action applies to the current selection and queue position.
 * The wide toolbar and the compact overflow menu share these rules so the same
 * action is never enabled in one layout and disabled in the other.
 */
export function torrentActionEnabled(
  action: TorrentActionId,
  row: TorrentDto_Serialize | undefined,
  queueIndex: number,
  queueLength: number,
): boolean {
  if (row === undefined) {
    return false;
  }
  switch (action) {
    case "pause":
      return row.state !== "paused";
    case "resume":
      return !RESUME_DISABLED_STATES.includes(row.state);
    case "forceStart":
      return !row.forceStart;
    case "moveUp":
      return queueIndex > 0;
    case "moveDown":
      return queueIndex >= 0 && queueIndex < queueLength - 1;
    case "recheck":
    case "details":
    case "labels":
    case "remove":
      return true;
    default:
      return false;
  }
}

/** Compact overflow entries with their shared enablement rules. */
export function compactOverflowMenu(
  row: TorrentDto_Serialize | undefined,
  queueIndex: number,
  queueLength: number,
): { readonly id: CompactOverflowActionId; readonly enabled: boolean }[] {
  return COMPACT_OVERFLOW_ACTIONS.map((id) => ({
    id,
    enabled: torrentActionEnabled(id, row, queueIndex, queueLength),
  }));
}

/** Columns that remain visible in the compact torrent table, in table order. */
export const COMPACT_TORRENT_COLUMN_IDS = ["name", "status", "progress"] as const;

const COMPACT_TORRENT_COLUMN_WIDTHS: Readonly<Record<string, string>> = {
  name: "minmax(0, 1fr)",
  status: "5.5rem",
  progress: "4.5rem",
};

/**
 * Keeps the full column set on wide layouts or narrows it to the compact
 * columns with widths that fit a phone without horizontal scrolling.
 */
export function torrentTableColumns<T>(
  columns: readonly TableColumn<T>[],
  compact: boolean,
): TableColumn<T>[] {
  if (!compact) {
    return [...columns];
  }
  return columns
    .filter((column) => (COMPACT_TORRENT_COLUMN_IDS as readonly string[]).includes(column.id))
    .map((column) => {
      const width = COMPACT_TORRENT_COLUMN_WIDTHS[column.id];
      return width === undefined ? column : { ...column, width };
    });
}
