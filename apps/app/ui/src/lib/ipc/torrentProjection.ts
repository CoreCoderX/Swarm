// Snapshot + delta projection rules for the core torrent stream (ADR-0007).
//
// Rust owns the list; the UI rebuilds its projection from the first snapshot
// and contiguous deltas. Any violation marks the projection stale so the store
// opens a fresh channel and waits for a new snapshot instead of guessing at
// missing rows.

import { IPC_PROTOCOL_VERSION, type TorrentDto_Serialize } from "./bindings";
import type { ProjectionStatus, StreamRejection } from "./projection";

/** UI projection of the torrent list stream. */
export interface TorrentProjection {
  status: ProjectionStatus;
  lastSeq: number;
  rows: readonly TorrentDto_Serialize[];
}

/** Projection before any envelope has been accepted. */
export const EMPTY_TORRENT_PROJECTION: TorrentProjection = {
  status: "idle",
  lastSeq: 0,
  rows: [],
};

/** Result of feeding one core stream channel message to the projection. */
export type TorrentEnvelopeResult =
  | { accepted: true; state: TorrentProjection }
  | { accepted: false; reason: StreamRejection; state: TorrentProjection };

function isRecord(value: unknown): value is Record<string, unknown> {
  return typeof value === "object" && value !== null;
}

function isNonNegativeSafeInteger(value: unknown): value is number {
  return typeof value === "number" && Number.isSafeInteger(value) && value >= 0;
}

function isNonNegativeFinite(value: unknown): value is number {
  return typeof value === "number" && Number.isFinite(value) && value >= 0;
}

function isNullableFinite(value: unknown): value is number | null {
  return value === null || (typeof value === "number" && Number.isFinite(value));
}

function isSeedGoal(value: unknown): boolean {
  if (!isRecord(value)) {
    return false;
  }
  return (
    isNullableFinite(value.ratio) &&
    isNullableFinite(value.timeMinutes) &&
    typeof value.action === "string"
  );
}

function isTorrentRow(value: unknown): value is TorrentDto_Serialize {
  if (!isRecord(value)) {
    return false;
  }
  const rateLimits = value.rateLimits;
  return (
    typeof value.infoHash === "string" &&
    value.infoHash.length > 0 &&
    typeof value.name === "string" &&
    typeof value.outputFolder === "string" &&
    isNonNegativeSafeInteger(value.queuePosition) &&
    typeof value.state === "string" &&
    typeof value.forceStart === "boolean" &&
    isNonNegativeSafeInteger(value.totalBytes) &&
    isNonNegativeSafeInteger(value.progressBytes) &&
    isNonNegativeSafeInteger(value.uploadedBytes) &&
    isNonNegativeFinite(value.downloadSpeedBps) &&
    isNonNegativeFinite(value.uploadSpeedBps) &&
    typeof value.finished === "boolean" &&
    (value.progress === null || isNonNegativeFinite(value.progress)) &&
    (value.ratio === null || isNonNegativeFinite(value.ratio)) &&
    (value.etaSeconds === null || isNonNegativeSafeInteger(value.etaSeconds)) &&
    isSeedGoal(value.seedGoal) &&
    typeof value.seedGoalReached === "boolean" &&
    Array.isArray(value.labels) &&
    value.labels.every((label) => typeof label === "string") &&
    isNonNegativeSafeInteger(value.addedAtMs) &&
    (rateLimits === null ||
      (isRecord(rateLimits) &&
        isNonNegativeSafeInteger(rateLimits.downloadBps) &&
        isNonNegativeSafeInteger(rateLimits.uploadBps)))
  );
}

function sortRows(rows: TorrentDto_Serialize[]): TorrentDto_Serialize[] {
  return rows.sort((left, right) => left.queuePosition - right.queuePosition);
}

function reject(state: TorrentProjection, reason: StreamRejection): TorrentEnvelopeResult {
  return { accepted: false, reason, state: { ...state, status: "stale" } };
}

/** Keeps the last rows visible while a fresh channel waits for its snapshot. */
export function resetTorrentStream(state: TorrentProjection): TorrentProjection {
  return { status: "idle", lastSeq: 0, rows: state.rows };
}

/**
 * Feeds one core stream channel message into the torrent projection.
 *
 * Rules mirror the sample stream: the envelope must carry the current protocol
 * version and a positive safe-integer sequence number; a snapshot replaces the
 * list when its sequence number is newer; a delta applies only on top of a
 * current projection with a contiguous sequence number. Every rejection marks
 * the projection stale until a new snapshot is accepted.
 */
export function applyTorrentEnvelope(
  state: TorrentProjection,
  raw: unknown,
): TorrentEnvelopeResult {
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
    if (!isRecord(snapshot) || !Array.isArray(snapshot.torrents)) {
      return reject(state, "malformed_payload");
    }
    if (!snapshot.torrents.every(isTorrentRow)) {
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
        rows: sortRows([...snapshot.torrents]),
      },
    };
  }

  if (payload.type === "delta") {
    const delta = payload.delta;
    if (
      !isRecord(delta) ||
      !Array.isArray(delta.upserted) ||
      !Array.isArray(delta.removed) ||
      !delta.removed.every((hash): hash is string => typeof hash === "string") ||
      !delta.upserted.every(isTorrentRow)
    ) {
      return reject(state, "malformed_payload");
    }
    if (state.status !== "current") {
      return reject(state, "snapshot_required");
    }
    if (seq !== state.lastSeq + 1) {
      return reject(state, seq <= state.lastSeq ? "out_of_order" : "sequence_gap");
    }
    // Statistics-only updates arrive for visible rows without changing order.
    // Replacing rows in place keeps untouched row identities stable so the
    // table does not re-render every row on each coalesced stats tick.
    if (delta.removed.length === 0) {
      if (delta.upserted.length === 0) {
        return {
          accepted: true,
          state: { status: "current", lastSeq: seq, rows: state.rows },
        };
      }
      const upserts = new Map<string, TorrentDto_Serialize>();
      for (const row of delta.upserted) {
        upserts.set(row.infoHash, row);
      }
      const indexByHash = new Map<string, number>();
      state.rows.forEach((row, index) => {
        indexByHash.set(row.infoHash, index);
      });
      let inPlace = true;
      for (const [hash, row] of upserts) {
        const index = indexByHash.get(hash);
        if (index === undefined || state.rows[index]?.queuePosition !== row.queuePosition) {
          inPlace = false;
          break;
        }
      }
      if (inPlace) {
        const rows = state.rows.slice();
        for (const [hash, row] of upserts) {
          const index = indexByHash.get(hash);
          if (index !== undefined) {
            rows[index] = row;
          }
        }
        return {
          accepted: true,
          state: { status: "current", lastSeq: seq, rows },
        };
      }
    }
    const byHash = new Map<string, TorrentDto_Serialize>();
    for (const row of state.rows) {
      byHash.set(row.infoHash, row);
    }
    for (const hash of delta.removed) {
      byHash.delete(hash);
    }
    for (const row of delta.upserted) {
      byHash.set(row.infoHash, row);
    }
    return {
      accepted: true,
      state: {
        status: "current",
        lastSeq: seq,
        rows: sortRows([...byHash.values()]),
      },
    };
  }

  return reject(state, "unknown_variant");
}
