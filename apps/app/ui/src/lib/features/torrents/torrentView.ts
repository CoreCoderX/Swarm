// Pure view helpers shared by the torrent screens and dialogs.
//
// Filtering, label/state wording, and text-input parsing live here so the
// Svelte components stay focused on layout and the helpers can be unit tested
// without a DOM. Rust remains the source of truth for validation; these
// helpers only shape user input into request DTOs.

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
