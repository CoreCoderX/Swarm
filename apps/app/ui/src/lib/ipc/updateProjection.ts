// Snapshot + status projection rules for the update stream (ADR-0007).
//
// Rust owns the updater state machine; the UI projects the initial snapshot
// plus contiguous status transitions into one update status. Release metadata
// and errors arrive from the network and are re-validated here before they
// reach components: any violation marks the projection stale so the store opens
// a fresh channel and waits for a new snapshot. The last accepted status
// survives reconnects so the screen never blanks while the channel is replaced.

import { IPC_PROTOCOL_VERSION, type AppError, type UpdatePhaseDto } from "./bindings";
import type { UpdateStatusDto_Serialize } from "./bindings";
import type { ProjectionStatus, StreamRejection } from "./projection";

/** UI projection of the update stream. */
export interface UpdateProjection {
  status: ProjectionStatus;
  lastSeq: number;
  update: UpdateStatusDto_Serialize | null;
}

/** Projection before any envelope has been accepted. */
export const EMPTY_UPDATE_PROJECTION: UpdateProjection = {
  status: "idle",
  lastSeq: 0,
  update: null,
};

/** Result of feeding one update channel message to the projection. */
export type UpdateEnvelopeResult =
  | { accepted: true; state: UpdateProjection }
  | { accepted: false; reason: StreamRejection; state: UpdateProjection };

const INVALID = Symbol("invalid");
type Parsed<T> = T | typeof INVALID;

const PHASES: readonly UpdatePhaseDto[] = [
  "disabled",
  "unconfigured",
  "unsupported",
  "idle",
  "checking",
  "up_to_date",
  "available",
  "downloading",
  "ready",
  "installing",
  "error",
];

function isRecord(value: unknown): value is Record<string, unknown> {
  return typeof value === "object" && value !== null && !Array.isArray(value);
}

function isPhase(value: unknown): value is UpdatePhaseDto {
  return typeof value === "string" && PHASES.includes(value as UpdatePhaseDto);
}

function isNullableString(value: unknown): value is string | null {
  return value === null || typeof value === "string";
}

function isByteCount(value: unknown): value is number {
  return typeof value === "number" && Number.isSafeInteger(value) && value >= 0;
}

function parseNullableByteCount(value: unknown): Parsed<number | null> {
  if (value === null) {
    return null;
  }
  return isByteCount(value) ? value : INVALID;
}

function parseError(value: unknown): Parsed<AppError | null> {
  if (value === null) {
    return null;
  }
  if (!isRecord(value)) {
    return INVALID;
  }
  const { code, message_key: messageKey, details } = value;
  if (typeof code !== "string" || typeof messageKey !== "string" || !isRecord(details)) {
    return INVALID;
  }
  const normalized: Record<string, string> = {};
  for (const [key, entry] of Object.entries(details)) {
    if (typeof entry !== "string") {
      return INVALID;
    }
    normalized[key] = entry;
  }
  return { code, message_key: messageKey, details: normalized };
}

function parseStatus(value: unknown): Parsed<UpdateStatusDto_Serialize> {
  if (!isRecord(value)) {
    return INVALID;
  }
  const {
    phase,
    currentVersion,
    availableVersion,
    releaseNotes,
    releaseDate,
    downloadedBytes,
    totalBytes,
    error,
  } = value;
  if (!isPhase(phase) || typeof currentVersion !== "string") {
    return INVALID;
  }
  if (
    !isNullableString(availableVersion) ||
    !isNullableString(releaseNotes) ||
    !isNullableString(releaseDate)
  ) {
    return INVALID;
  }
  if (!isByteCount(downloadedBytes)) {
    return INVALID;
  }
  const parsedTotal = parseNullableByteCount(totalBytes);
  if (parsedTotal === INVALID) {
    return INVALID;
  }
  const parsedError = parseError(error);
  if (parsedError === INVALID) {
    return INVALID;
  }
  return {
    phase,
    currentVersion,
    availableVersion,
    releaseNotes,
    releaseDate,
    downloadedBytes,
    totalBytes: parsedTotal,
    error: parsedError,
  };
}

function reject(state: UpdateProjection, reason: StreamRejection): UpdateEnvelopeResult {
  return { accepted: false, reason, state: { ...state, status: "stale" } };
}

/** Keeps the last accepted status while a fresh channel waits for its snapshot. */
export function resetUpdateStream(state: UpdateProjection): UpdateProjection {
  return { status: "idle", lastSeq: 0, update: state.update };
}

/**
 * Feeds one update channel message into the projection.
 *
 * Rules:
 * 1. The envelope must carry the current protocol version, a positive
 *    safe-integer `seq`, a finite `emittedAtMs`, and an object `payload` with
 *    a string `type`.
 * 2. A `snapshot` replaces the status when its `seq` is newer than the last
 *    accepted sequence.
 * 3. A `status` is accepted only while the projection is `current` and `seq`
 *    is exactly `lastSeq + 1`.
 * 4. Unknown payload types are rejected as `unknown_variant` and malformed
 *    known payloads as `malformed_payload`. Every rejection marks the
 *    projection stale until a new snapshot is accepted.
 */
export function applyUpdateEnvelope(state: UpdateProjection, raw: unknown): UpdateEnvelopeResult {
  if (!isRecord(raw)) {
    return reject(state, "malformed_envelope");
  }
  const { protocolVersion, seq, emittedAtMs, payload } = raw;
  if (typeof protocolVersion !== "number") {
    return reject(state, "malformed_envelope");
  }
  if (protocolVersion !== IPC_PROTOCOL_VERSION) {
    return reject(state, "protocol_version_mismatch");
  }
  if (typeof seq !== "number" || !Number.isSafeInteger(seq) || seq < 1) {
    return reject(state, "malformed_envelope");
  }
  if (typeof emittedAtMs !== "number" || !Number.isFinite(emittedAtMs)) {
    return reject(state, "malformed_envelope");
  }
  if (!isRecord(payload) || typeof payload.type !== "string") {
    return reject(state, "malformed_envelope");
  }

  if (payload.type === "snapshot") {
    const status = parseStatus(payload.status);
    if (status === INVALID) {
      return reject(state, "malformed_payload");
    }
    if (seq <= state.lastSeq) {
      return reject(state, "out_of_order");
    }
    return {
      accepted: true,
      state: {
        status: "current",
        lastSeq: seq,
        update: status,
      },
    };
  }

  if (payload.type === "status") {
    const status = parseStatus(payload.status);
    if (status === INVALID) {
      return reject(state, "malformed_payload");
    }
    if (state.status !== "current") {
      return reject(state, "snapshot_required");
    }
    if (seq !== state.lastSeq + 1) {
      return reject(state, seq <= state.lastSeq ? "out_of_order" : "sequence_gap");
    }
    return {
      accepted: true,
      state: {
        status: "current",
        lastSeq: seq,
        update: status,
      },
    };
  }

  return reject(state, "unknown_variant");
}
