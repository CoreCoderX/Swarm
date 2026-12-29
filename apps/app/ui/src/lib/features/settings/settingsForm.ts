// Pure parsing and backend-field mapping helpers for the Settings screen.
//
// Text inputs hold strings while the core validates the semantic ranges; these
// helpers only turn form text into typed wire values, format initial values,
// and attach a localized backend field error to the matching form field(s).

import { describeError, type AppError } from "#lib/ipc/index.ts";

/** Result of parsing one form field. */
export type ParseResult<T> = { readonly ok: true; readonly value: T } | { readonly ok: false };

const INVALID = { ok: false } as const;

function valid<T>(value: T): ParseResult<T> {
  return { ok: true, value };
}

/** Parses an optional integer field; empty input maps to `null`. */
export function parseOptionalInteger(text: string): ParseResult<number | null> {
  const trimmed = text.trim();
  if (trimmed === "") {
    return valid(null);
  }
  if (!/^[+-]?\d+$/u.test(trimmed)) {
    return INVALID;
  }
  const value = Number(trimmed);
  if (!Number.isSafeInteger(value)) {
    return INVALID;
  }
  return valid(value);
}

/** Parses a required integer field; empty input is invalid. */
export function parseInteger(text: string): ParseResult<number> {
  const result = parseOptionalInteger(text);
  if (!result.ok || result.value === null) {
    return INVALID;
  }
  return valid(result.value);
}

/** Parses an optional decimal field; empty input maps to `null`. */
export function parseOptionalNumber(text: string): ParseResult<number | null> {
  const trimmed = text.trim();
  if (trimmed === "") {
    return valid(null);
  }
  if (!/^[+-]?(?:\d+\.?\d*|\.\d+)$/u.test(trimmed)) {
    return INVALID;
  }
  const value = Number(trimmed);
  if (!Number.isFinite(value)) {
    return INVALID;
  }
  return valid(value);
}

/** Formats an optional numeric setting for a text field. */
export function formatOptionalNumber(value: number | null | undefined): string {
  return value === null || value === undefined ? "" : String(value);
}

/**
 * Sends whitespace-only optional text as `null` and keeps other input intact
 * so backend validation (for example interface-name whitespace) still runs.
 */
export function optionalText(text: string): string | null {
  return text.trim() === "" ? null : text;
}

/** Splits a whitespace-separated argument string into direct argv entries. */
export function splitArgs(text: string): string[] {
  const trimmed = text.trim();
  return trimmed === "" ? [] : trimmed.split(/\s+/u);
}

/**
 * Returns an `errorText` prop object only when a message exists, so callers
 * can spread it into a `TextField` without passing `undefined` under
 * `exactOptionalPropertyTypes`.
 */
export function errorTextProps(
  message: string | undefined,
): { errorText: string } | Record<string, never> {
  return message === undefined ? {} : { errorText: message };
}

/**
 * Maps one backend field error to inline messages keyed by form field.
 * Multiple keys are allowed for backend fields that cover more than one input.
 */
export function fieldErrorsFor(
  error: AppError | null,
  fields: Readonly<Record<string, readonly string[]>>,
): Record<string, string> {
  if (error === null) {
    return {};
  }
  const field = error.details.field;
  if (field === undefined) {
    return {};
  }
  const keys = fields[field];
  if (keys === undefined) {
    return {};
  }
  const message = describeError(error);
  const errors: Record<string, string> = {};
  for (const key of keys) {
    errors[key] = message;
  }
  return errors;
}

/**
 * Localized section-level message, shown only when the error did not map to
 * an inline field, so one error is never announced twice in the same section.
 */
export function unmappedError(error: AppError, mapped: Readonly<Record<string, string>>): string {
  return Object.keys(mapped).length === 0 ? describeError(error) : "";
}

export const CONNECTION_FIELD_MAP = {
  listen_port: ["listenPort"],
  listen_mode: ["listenMode"],
  proxy_url: ["proxyUrl"],
  bind_device_name: ["bindDeviceName"],
  kill_switch: ["killSwitch"],
} as const;

export const BITTORRENT_FIELD_MAP = {
  enable_dht: ["enableDht"],
  enable_trackers: ["enableTrackers"],
  enable_local_discovery: ["enableLocalDiscovery"],
  enable_upnp: ["enableUpnp"],
} as const;

export const SPEED_FIELD_MAP = {
  // The core reports the same field names for both limit sets (normal and
  // alternate), so mark both matching inputs instead of guessing which set
  // was rejected.
  download_bps: ["normalDownload", "alternateDownload"],
  upload_bps: ["normalUpload", "alternateUpload"],
  days: ["days"],
  start_minute: ["start"],
  end_minute: ["end"],
} as const;

export const QUEUE_FIELD_MAP = {
  max_active_downloads: ["maxActiveDownloads"],
  max_active_seeds: ["maxActiveSeeds"],
} as const;

export const SEEDING_FIELD_MAP = {
  ratio: ["ratio"],
  time_minutes: ["timeMinutes"],
  action: ["action"],
} as const;

export const COMPLETION_FIELD_MAP = {
  program: ["program"],
  args: ["args"],
} as const;

export const PATHS_FIELD_MAP = {
  download_root: ["downloadRoot"],
} as const;

export const WATCH_FIELD_MAP = {
  watch_folder: ["watchFolder"],
  watch_output_folder: ["watchOutput"],
} as const;

export const APPEARANCE_FIELD_MAP = {
  theme: ["theme"],
  density: ["density"],
  direction: ["direction"],
} as const;

export const ADVANCED_FIELD_MAP = {
  max_pending_incoming_handshake_checks: ["handshakes"],
} as const;

export const SEARCH_FIELD_MAP = {
  prowlarr_url: ["prowlarrUrl"],
  torznab_url: ["torznabUrl"],
  api_key: ["apiKey"],
} as const;

export const LABEL_FIELD_MAP = {
  label: ["labels"],
} as const;
