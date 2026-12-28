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
