// Error envelope normalization and message catalog (ADR-0007).
//
// Rust commands fail with `{ code, message_key, details }`; this module gives
// the UI one normalized shape for every rejection and turns `message_key` into
// the English catalog entry. Rust never sends user-facing prose.

import type { AppError } from "./bindings";

/** Code synthesized for rejections that are not a typed error envelope. */
export const IPC_UNAVAILABLE_CODE = "ipc_unavailable";

/** Message key paired with {@link IPC_UNAVAILABLE_CODE}. */
export const IPC_UNAVAILABLE_MESSAGE_KEY = "error.ipc.unavailable";

/** Message key used when a code or key is unknown (for example, a newer shell). */
export const INTERNAL_MESSAGE_KEY = "error.ipc.internal";

const INTERNAL_MESSAGE = "Something went wrong inside the app.";

const MESSAGES: Readonly<Record<string, string>> = {
  [INTERNAL_MESSAGE_KEY]: INTERNAL_MESSAGE,
  [IPC_UNAVAILABLE_MESSAGE_KEY]: "The app shell is not reachable. Restart Swarm and try again.",
  "error.ipc.invalid_request": "The request was not valid.",
  "error.hello.add_failed": "The torrent could not be added.",
  "error.hello.invalid_path": "The download folder path is not valid.",
  "error.hello.invalid_url": "Enter a valid http or https torrent URL.",
  "error.hello.multiple_torrents": "The saved session contains more than one torrent.",
  "error.hello.network_unavailable": "Network status is not available yet.",
  "error.hello.no_url": "Enter a torrent URL to start.",
  "error.hello.not_applicable": "This permission is not needed on this Android version.",
  "error.hello.not_ready": "App storage is still being prepared. Try again in a moment.",
  "error.hello.not_running": "No torrent is running.",
  "error.hello.platform": "The platform service returned an error.",
  "error.hello.session_cleanup_failed": "Could not clean up the previous session.",
  "error.hello.session_failed": "Could not start the download session.",
  "error.hello.storage_unavailable": "App storage is not available.",
  "error.hello.unsupported": "This feature is not available on this platform.",
  "error.hello.unsupported_scheme": "Only http and https torrent URLs are supported.",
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
 * Returns the user-facing message for an error, localizing its `message_key`.
 *
 * Unknown keys, including codes introduced by a newer shell, fall back to the
 * `internal` message so an unrecognized error is never shown as raw JSON.
 */
export function formatError(error: unknown): string {
  const normalized = toAppError(error);
  return MESSAGES[normalized.message_key] ?? INTERNAL_MESSAGE;
}
