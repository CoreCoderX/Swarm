// Snapshot + source projection rules for the external-source stream (ADR-0007).
//
// Rust queues validated `magnet:` links and `.torrent` files opened through the
// OS. The UI projects the snapshot plus contiguous live sources into a queue;
// any violation marks the projection stale so the store opens a fresh channel
// and waits for a new snapshot instead of guessing at missing sources. The
// unconsumed queue survives reconnects because Rust only replays sources that
// were queued while no UI channel was subscribed.

import { IPC_PROTOCOL_VERSION, type ExternalSourceDto_Serialize } from "./bindings";
import type { ProjectionStatus, StreamRejection } from "./projection";

/** UI projection of the external-source stream. */
export interface ExternalSourceProjection {
  status: ProjectionStatus;
  lastSeq: number;
  queue: readonly ExternalSourceDto_Serialize[];
}

/** Projection before any envelope has been accepted. */
export const EMPTY_EXTERNAL_SOURCE_PROJECTION: ExternalSourceProjection = {
  status: "idle",
  lastSeq: 0,
  queue: [],
};

/** Result of feeding one external-source channel message to the projection. */
export type ExternalSourceEnvelopeResult =
  | { accepted: true; state: ExternalSourceProjection }
  | { accepted: false; reason: StreamRejection; state: ExternalSourceProjection };

const INVALID = Symbol("invalid");
type Parsed<T> = T | typeof INVALID;

function isRecord(value: unknown): value is Record<string, unknown> {
  return typeof value === "object" && value !== null && !Array.isArray(value);
}

function isNonEmptyString(value: unknown): value is string {
  return typeof value === "string" && value.trim().length > 0;
}

function isNonEmptyByteArray(value: unknown): value is number[] {
  if (!Array.isArray(value) || value.length === 0) {
    return false;
  }
  for (const entry of value) {
    if (typeof entry !== "number" || !Number.isInteger(entry) || entry < 0 || entry > 0xff) {
      return false;
    }
  }
  return true;
}

function parseExternalSource(value: unknown): Parsed<ExternalSourceDto_Serialize> {
  if (!isRecord(value)) {
    return INVALID;
  }
  const { kind, text, fileName, fileBytes } = value;
  if (kind === "magnet") {
    if (!isNonEmptyString(text) || fileName !== null || fileBytes !== null) {
      return INVALID;
    }
    return { kind, text, fileName: null, fileBytes: null };
  }
  if (kind === "file") {
    if (text !== "" || !isNonEmptyString(fileName) || !isNonEmptyByteArray(fileBytes)) {
      return INVALID;
    }
    return { kind, text: "", fileName, fileBytes };
  }
  return INVALID;
}

function parseSourceArray(value: unknown): Parsed<ExternalSourceDto_Serialize[]> {
  if (!Array.isArray(value)) {
    return INVALID;
  }
  const sources: ExternalSourceDto_Serialize[] = [];
  for (const entry of value) {
    const parsed = parseExternalSource(entry);
    if (parsed === INVALID) {
      return INVALID;
    }
    sources.push(parsed);
  }
  return sources;
}

function reject(
  state: ExternalSourceProjection,
  reason: StreamRejection,
): ExternalSourceEnvelopeResult {
  return { accepted: false, reason, state: { ...state, status: "stale" } };
}

/** Keeps unconsumed queued sources while a fresh channel waits for its snapshot. */
export function resetExternalSourceStream(
  state: ExternalSourceProjection,
): ExternalSourceProjection {
  return { status: "idle", lastSeq: 0, queue: state.queue };
}

/**
 * Feeds one external-source channel message into the projection.
 *
 * Rules:
 * 1. The envelope must carry the current protocol version, a positive
 *    safe-integer `seq`, a finite `emittedAtMs`, and an object `payload` with
 *    a string `type`.
 * 2. A `snapshot` replaces the pending set when its `seq` is newer than the
 *    last accepted sequence. Its pending sources are appended after any
 *    locally unconsumed ones so a reconnect never drops a queued dialog.
 * 3. A `source` is accepted only while the projection is `current` and `seq`
 *    is exactly `lastSeq + 1`; it appends to the queue.
 * 4. Unknown payload types are rejected as `unknown_variant` and malformed
 *    known payloads as `malformed_payload`. Every rejection marks the
 *    projection stale until a new snapshot is accepted.
 */
export function applyExternalSourceEnvelope(
  state: ExternalSourceProjection,
  raw: unknown,
): ExternalSourceEnvelopeResult {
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
    const pending = parseSourceArray(payload.pending);
    if (pending === INVALID) {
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
        queue: [...state.queue, ...pending],
      },
    };
  }

  if (payload.type === "source") {
    const source = parseExternalSource(payload.source);
    if (source === INVALID) {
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
        queue: [...state.queue, source],
      },
    };
  }

  return reject(state, "unknown_variant");
}
