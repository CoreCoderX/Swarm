// Snapshot + delta projection rules for channel streams (ADR-0007).
//
// Rust owns the truth; the UI rebuilds its projection from the first snapshot
// and contiguous deltas. Any violation marks the projection stale so the
// caller requests a fresh snapshot instead of guessing at missing state.

import { IPC_PROTOCOL_VERSION } from "./bindings";

/** Lifecycle of a UI projection rebuilt from a channel stream. */
export type ProjectionStatus = "idle" | "current" | "stale";

/** UI projection of the sample command's stream. */
export interface SampleProjection {
  status: ProjectionStatus;
  label: string | null;
  counter: number | null;
  lastSeq: number;
}

/** Projection before any envelope has been accepted. */
export const EMPTY_SAMPLE_PROJECTION: SampleProjection = {
  status: "idle",
  label: null,
  counter: null,
  lastSeq: 0,
};

/** Reason an envelope was rejected; every rejection marks the projection stale. */
export type StreamRejection =
  | "malformed_envelope"
  | "protocol_version_mismatch"
  | "snapshot_required"
  | "out_of_order"
  | "sequence_gap"
  | "unknown_variant"
  | "malformed_payload";

/** Result of feeding one channel message to the projection. */
export type EnvelopeResult =
  | { accepted: true; state: SampleProjection }
  | { accepted: false; reason: StreamRejection; state: SampleProjection };

function isRecord(value: unknown): value is Record<string, unknown> {
  return typeof value === "object" && value !== null;
}

function isNonNegativeSafeInteger(value: unknown): value is number {
  return typeof value === "number" && Number.isSafeInteger(value) && value >= 0;
}

function reject(state: SampleProjection, reason: StreamRejection): EnvelopeResult {
  return { accepted: false, reason, state: { ...state, status: "stale" } };
}

/**
 * Feeds one channel message (envelope plus payload) into the projection.
 *
 * Rules, in order:
 * 1. The envelope must carry `protocolVersion`, a positive safe-integer
 *    `seq`, a finite `emittedAtMs`, and an object `payload`. A wrong protocol
 *    version is rejected as `protocol_version_mismatch`; any other envelope
 *    shape problem is `malformed_envelope`.
 * 2. A `snapshot` replaces the projection when its `seq` is greater than the
 *    last accepted sequence number. It may skip sequences because it is
 *    complete state; a fresh channel starts at seq 1 and is fed into
 *    {@link EMPTY_SAMPLE_PROJECTION} so its first snapshot is accepted.
 * 3. A `delta` is accepted only while the projection is `current` and `seq`
 *    is exactly `lastSeq + 1`; it adds `counterDelta` to the counter. Before a
 *    snapshot it is rejected as `snapshot_required`; after a gap or any other
 *    rejection it stays rejected until a snapshot arrives.
 * 4. Unknown payload types are rejected as `unknown_variant` and malformed
 *    known payloads as `malformed_payload`.
 *
 * `raw` is typed `unknown` because channel messages cross the IPC boundary
 * and may come from a newer shell or a corrupted stream; every field read is
 * validated instead of trusting the generated TypeScript type at runtime.
 */
export function applySampleEnvelope(state: SampleProjection, raw: unknown): EnvelopeResult {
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
    const snapshot = payload.snapshot;
    if (
      !isRecord(snapshot) ||
      typeof snapshot.label !== "string" ||
      !isNonNegativeSafeInteger(snapshot.counter)
    ) {
      return reject(state, "malformed_payload");
    }
    if (seq <= state.lastSeq) {
      return reject(state, "out_of_order");
    }
    return {
      accepted: true,
      state: {
        status: "current",
        label: snapshot.label,
        counter: snapshot.counter,
        lastSeq: seq,
      },
    };
  }

  if (payload.type === "delta") {
    const delta = payload.delta;
    if (!isRecord(delta) || !isNonNegativeSafeInteger(delta.counterDelta)) {
      return reject(state, "malformed_payload");
    }
    if (state.status !== "current" || state.counter === null) {
      return reject(state, "snapshot_required");
    }
    if (seq !== state.lastSeq + 1) {
      return reject(state, seq <= state.lastSeq ? "out_of_order" : "sequence_gap");
    }
    const counter = state.counter + delta.counterDelta;
    if (!Number.isSafeInteger(counter)) {
      return reject(state, "malformed_payload");
    }
    return {
      accepted: true,
      state: {
        status: "current",
        label: state.label,
        counter,
        lastSeq: seq,
      },
    };
  }

  return reject(state, "unknown_variant");
}
