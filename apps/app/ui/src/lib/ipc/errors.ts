// Error envelope normalization and message lookup (ADR-0007).
//
// Rust commands fail with `{ code, message_key, details }`; this module gives
// the UI one normalized shape for every rejection and localizes `message_key`
// through the English i18n catalog. Rust never sends user-facing prose.

import { t } from "../i18n/index.svelte.ts";
import type { MessageKey } from "../i18n/messages.ts";
import type { AppError } from "./bindings";

/** Code synthesized for rejections that are not a typed error envelope. */
export const IPC_UNAVAILABLE_CODE = "ipc_unavailable";

/** Message key paired with {@link IPC_UNAVAILABLE_CODE}. */
export const IPC_UNAVAILABLE_MESSAGE_KEY = "error.ipc.unavailable";

/** Message key used when a code or key is unknown (for example, a newer shell). */
export const INTERNAL_MESSAGE_KEY = "error.ipc.internal";

const KNOWN_MESSAGE_KEYS: Readonly<Record<string, MessageKey>> = {
  "error.ipc.internal": "error.ipc.internal",
  "error.ipc.unavailable": "error.ipc.unavailable",
  "error.ipc.invalid_request": "error.ipc.invalid_request",
  "error.core.torrent_not_found": "error.core.torrent_not_found",
  "error.core.torrent_exists": "error.core.torrent_exists",
  "error.domain.invalid_magnet": "error.domain.invalid_magnet",
  "error.domain.unsafe_path": "error.domain.unsafe_path",
  "error.domain.invalid_value": "error.domain.invalid_value",
  "error.engine.failure": "error.engine.failure",
  "error.search.invalid_query": "error.search.invalid_query",
  "error.search.cancelled": "error.search.cancelled",
  "error.search.unavailable": "error.search.unavailable",
  "error.search.rate_limited": "error.search.rate_limited",
  "error.search.provider_failed": "error.search.provider_failed",
  "error.search.download_failed": "error.search.download_failed",
  "error.search.key_missing": "error.search.key_missing",
  "error.search.secret_unavailable": "error.search.secret_unavailable",
  "error.playback.not_active": "error.playback.not_active",
  "error.playback.stream_failed": "error.playback.stream_failed",
  "error.playback.external_rejected": "error.playback.external_rejected",
  "error.playback.player_failed": "error.playback.player_failed",
  "error.playback.external_launch_failed": "error.playback.external_launch_failed",
  "error.desktop.autostart_failed": "error.desktop.autostart_failed",
  "error.mobile.unsupported": "error.mobile.unsupported",
  "error.mobile.permission_failed": "error.mobile.permission_failed",
  "error.mobile.unavailable": "error.mobile.unavailable",
  "error.update.unconfigured": "error.update.unconfigured",
  "error.update.disabled": "error.update.disabled",
  "error.update.unsupported": "error.update.unsupported",
  "error.update.check_failed": "error.update.check_failed",
  "error.update.download_failed": "error.update.download_failed",
  "error.update.install_failed": "error.update.install_failed",
  "error.update.cancelled": "error.update.cancelled",
  "error.update.busy": "error.update.busy",
  "error.update.not_ready": "error.update.not_ready",
};

/** Localized explanations keyed by the `details.rule` tokens Rust emits. */
const RULE_MESSAGE_KEYS: Readonly<Record<string, MessageKey>> = {
  empty: "error.rule.empty",
  zero: "error.rule.zero",
  out_of_range: "error.rule.out_of_range",
  too_large: "error.rule.too_large",
  too_long: "error.rule.too_long",
  too_many: "error.rule.too_many",
  invalid: "error.rule.invalid",
  invalid_character: "error.rule.invalid_character",
  control_character: "error.rule.control_character",
  control_chars: "error.rule.control_chars",
  separator: "error.rule.separator",
  extension: "error.rule.extension",
  unexpected: "error.rule.unexpected",
  os_error: "error.rule.os_error",
  flatpak: "error.rule.flatpak",
  relative: "error.rule.relative",
  encoding: "error.rule.encoding",
  nul: "error.rule.nul",
  invalid_root: "error.rule.invalid_root",
  whitespace: "error.rule.whitespace",
  unparseable: "error.rule.unparseable",
  scheme: "error.rule.scheme",
  missing_host: "error.rule.missing_host",
  missing_port: "error.rule.missing_port",
  credentials: "error.rule.credentials",
  path: "error.rule.path",
  extra_component: "error.rule.extra_component",
  interface_required: "error.rule.interface_required",
  priority_count: "error.rule.priority_count",
  priority_conflict: "error.rule.priority_conflict",
  mismatch: "error.rule.mismatch",
  missing: "error.rule.missing",
  duplicate: "error.rule.duplicate",
  required: "error.rule.required",
  host: "error.rule.missing_host",
  query_or_fragment: "error.rule.query_or_fragment",
  not_found: "error.rule.not_found",
  not_playable: "error.rule.not_playable",
  not_active_stream: "error.rule.not_active_stream",
  invalid_url: "error.rule.invalid_url",
  relative_path: "error.rule.relative_path",
  leading_dash: "error.rule.leading_dash",
  outside_root: "error.rule.outside_root",
  missing_file: "error.rule.missing_file",
  symlink_escape: "error.rule.symlink_escape",
  incomplete_file: "error.rule.incomplete_file",
  resolve_failed: "error.rule.resolve_failed",
  unsupported_platform: "error.rule.unsupported_platform",
  spawn_failed: "error.rule.spawn_failed",
  wait_failed: "error.rule.wait_failed",
  blocking_failed: "error.rule.blocking_failed",
  unknown: "error.rule.unknown",
  stream: "error.rule.stream",
  io: "error.rule.io",
  session_limit: "error.rule.session_limit",
  source: "error.rule.source",
  unavailable: "error.rule.unavailable",
  invalid_content_type: "error.rule.invalid_content_type",
  random: "error.rule.random",
  unconfigured: "error.rule.unconfigured",
  unsupported: "error.rule.unsupported",
  disabled: "error.rule.disabled",
  network: "error.rule.network",
  timeout: "error.rule.timeout",
  http: "error.rule.http",
  invalid_response: "error.rule.invalid_response",
  signature: "error.rule.signature",
  unsupported_format: "error.rule.unsupported_format",
  download_size: "error.rule.download_size",
  interface_unsupported: "error.rule.interface_unsupported",
  install: "error.rule.install",
  busy: "error.rule.busy",
  not_ready: "error.rule.not_ready",
  cancelled: "error.rule.cancelled",
};

/**
 * Field-specific overrides for rules whose generic wording names another
 * protocol (the proxy scheme rule shares its token with tracker validation).
 */
const FIELD_RULE_MESSAGE_KEYS: Readonly<Record<string, Readonly<Record<string, MessageKey>>>> = {
  proxy_url: {
    scheme: "error.field.proxy_url.scheme",
  },
  prowlarr_url: {
    scheme: "error.field.search_url.scheme",
  },
  torznab_url: {
    scheme: "error.field.search_url.scheme",
  },
};

/**
 * Code-specific rule overrides for rules whose generic wording belongs to a
 * different subsystem (the update `busy` rule also covers permission prompts).
 */
const CODE_RULE_MESSAGE_KEYS: Readonly<Record<string, Readonly<Record<string, MessageKey>>>> = {
  mobile_permission_failed: {
    busy: "error.mobile.permission_busy",
  },
};

function isRecord(value: unknown): value is Record<string, unknown> {
  return typeof value === "object" && value !== null;
}

function unavailable(): AppError {
  return {
    code: IPC_UNAVAILABLE_CODE,
    message_key: IPC_UNAVAILABLE_MESSAGE_KEY,
    details: {},
  };
}

/**
 * Normalizes a rejected command into the error envelope.
 *
 * A value that already matches `{ code, message_key, details }` with a string
 * map for `details` keeps its fields. Anything else (a framework rejection, a
 * transport failure, or a missing shell) becomes `ipc_unavailable` so callers
 * always handle one shape.
 */
export function toAppError(error: unknown): AppError {
  if (!isRecord(error)) {
    return unavailable();
  }
  const { code, message_key: messageKey, details } = error;
  if (typeof code !== "string" || typeof messageKey !== "string" || !isRecord(details)) {
    return unavailable();
  }
  const detailsCopy: Record<string, string> = {};
  for (const [key, value] of Object.entries(details)) {
    if (typeof value !== "string") {
      return unavailable();
    }
    detailsCopy[key] = value;
  }
  return { code, message_key: messageKey, details: detailsCopy };
}

/**
 * Maps an error to a catalog key.
 *
 * Known `message_key` values resolve to themselves; unknown keys, including
 * ones introduced by a newer shell, fall back to `error.ipc.internal` so an
 * unrecognized error is never shown as raw JSON.
 */
export function errorMessageKey(error: unknown): MessageKey {
  const normalized = toAppError(error);
  return KNOWN_MESSAGE_KEYS[normalized.message_key] ?? INTERNAL_MESSAGE_KEY;
}

/** Returns the localized user-facing message for an error. */
export function formatError(error: unknown): string {
  return t(errorMessageKey(error));
}

/**
 * Returns a localized, rule-specific message when the error carries a known
 * `details.rule` token, otherwise falls back to the `message_key` text.
 *
 * Used for inline field errors so a rejected field explains what the user can
 * change instead of the generic invalid-request sentence.
 */
export function describeError(error: unknown): string {
  const normalized = toAppError(error);
  const rule = normalized.details.rule;
  if (rule !== undefined) {
    const field = normalized.details.field;
    const fieldKey = field === undefined ? undefined : FIELD_RULE_MESSAGE_KEYS[field]?.[rule];
    const codeKey = CODE_RULE_MESSAGE_KEYS[normalized.code]?.[rule];
    const key = codeKey ?? fieldKey ?? RULE_MESSAGE_KEYS[rule];
    if (key !== undefined) {
      return t(key);
    }
  }
  return formatError(normalized);
}

/** Returns true when the error names the given backend field in its details. */
export function errorTargetsField(error: unknown, ...fields: string[]): boolean {
  const field = toAppError(error).details.field;
  return field !== undefined && fields.includes(field);
}
