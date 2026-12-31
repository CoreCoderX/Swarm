import { describe, expect, test } from "vitest";

import { IPC_PROTOCOL_VERSION, type UpdateStatusDto_Serialize } from "./bindings";
import type { StreamRejection } from "./projection";
import {
  EMPTY_UPDATE_PROJECTION,
  applyUpdateEnvelope,
  resetUpdateStream,
  type UpdateEnvelopeResult,
  type UpdateProjection,
} from "./updateProjection";

function status(overrides: Partial<UpdateStatusDto_Serialize> = {}): UpdateStatusDto_Serialize {
  return {
    phase: "idle",
    currentVersion: "0.1.0",
    availableVersion: null,
    releaseNotes: null,
    releaseDate: null,
    downloadedBytes: 0,
    totalBytes: null,
    error: null,
    ...overrides,
  };
}

function envelope(
  seq: number,
  payload: unknown,
  protocolVersion: number = IPC_PROTOCOL_VERSION,
): unknown {
  return { protocolVersion, seq, emittedAtMs: 1_798_425_600_000, payload };
}

function snapshot(seq: number, value: unknown): unknown {
  return envelope(seq, { type: "snapshot", status: value });
}

function statusEvent(seq: number, value: unknown): unknown {
  return envelope(seq, { type: "status", status: value });
}

function accepted(result: UpdateEnvelopeResult): UpdateProjection {
  if (!result.accepted) {
    throw new Error(`expected acceptance, got ${result.reason}`);
  }
  return result.state;
}

function rejected(result: UpdateEnvelopeResult): StreamRejection {
  if (result.accepted) {
    throw new Error("expected rejection");
  }
  return result.reason;
}

describe("update snapshot + status projection", () => {
  test("accepts a snapshot and contiguous live status updates", () => {
    const initial = status();
    const started = accepted(applyUpdateEnvelope(EMPTY_UPDATE_PROJECTION, snapshot(1, initial)));
    expect(started).toEqual({ status: "current", lastSeq: 1, update: initial });

    const available = status({
      phase: "available",
      availableVersion: "2.0.0",
      releaseNotes: "Line 1\nLine 2",
      releaseDate: "2026-01-02",
    });
    const second = accepted(applyUpdateEnvelope(started, statusEvent(2, available)));
    expect(second).toEqual({ status: "current", lastSeq: 2, update: available });

    const downloading = status({
      phase: "downloading",
      availableVersion: "2.0.0",
      downloadedBytes: 512,
      totalBytes: 1024,
    });
    const third = accepted(applyUpdateEnvelope(second, statusEvent(3, downloading)));
    expect(third).toEqual({ status: "current", lastSeq: 3, update: downloading });
  });

  test("accepts a structured error payload and normalizes its fields", () => {
    const value = {
      ...status({ phase: "error" }),
      error: {
        code: "update_download_failed",
        message_key: "error.update.download_failed",
        details: { rule: "signature" },
        extra: "dropped",
      },
      extra: "dropped",
    };
    const started = accepted(applyUpdateEnvelope(EMPTY_UPDATE_PROJECTION, snapshot(1, value)));
    expect(started.update).toEqual(
      status({
        phase: "error",
        error: {
          code: "update_download_failed",
          message_key: "error.update.download_failed",
          details: { rule: "signature" },
        },
      }),
    );
  });

  test("rejects a status before the first snapshot and recovers on a snapshot", () => {
    const early = applyUpdateEnvelope(EMPTY_UPDATE_PROJECTION, statusEvent(1, status()));
    expect(rejected(early)).toBe("snapshot_required");
    if (early.accepted) {
      throw new Error("expected rejection");
    }
    expect(early.state).toEqual({ status: "stale", lastSeq: 0, update: null });

    const recovered = accepted(
      applyUpdateEnvelope(early.state, snapshot(1, status({ phase: "up_to_date" }))),
    );
    expect(recovered.status).toBe("current");
    expect(recovered.update?.phase).toBe("up_to_date");
  });

  test("rejects a gap, keeps the last status, and requires a snapshot to recover", () => {
    const initial = status({ phase: "available", availableVersion: "2.0.0" });
    const started = accepted(applyUpdateEnvelope(EMPTY_UPDATE_PROJECTION, snapshot(1, initial)));

    const gapped = applyUpdateEnvelope(
      started,
      statusEvent(3, status({ phase: "downloading", downloadedBytes: 10 })),
    );
    expect(rejected(gapped)).toBe("sequence_gap");
    if (gapped.accepted) {
      throw new Error("expected rejection");
    }
    expect(gapped.state).toEqual({ status: "stale", lastSeq: 1, update: initial });

    const stale = applyUpdateEnvelope(gapped.state, statusEvent(2, status()));
    expect(rejected(stale)).toBe("snapshot_required");
    if (stale.accepted) {
      throw new Error("expected rejection");
    }
    expect(stale.state.update).toEqual(initial);

    const recovered = accepted(
      applyUpdateEnvelope(stale.state, snapshot(4, status({ phase: "installing" }))),
    );
    expect(recovered.status).toBe("current");
    expect(recovered.lastSeq).toBe(4);
    expect(recovered.update?.phase).toBe("installing");
  });

  test("rejects duplicate statuses and stale snapshots as out of order", () => {
    const started = accepted(applyUpdateEnvelope(EMPTY_UPDATE_PROJECTION, snapshot(1, status())));
    const second = accepted(applyUpdateEnvelope(started, statusEvent(2, status())));

    const duplicate = applyUpdateEnvelope(second, statusEvent(2, status({ phase: "checking" })));
    expect(rejected(duplicate)).toBe("out_of_order");
    if (duplicate.accepted) {
      throw new Error("expected rejection");
    }
    expect(duplicate.state.update).toEqual(second.update);

    const staleSnapshot = applyUpdateEnvelope(duplicate.state, snapshot(2, status()));
    expect(rejected(staleSnapshot)).toBe("out_of_order");
    if (staleSnapshot.accepted) {
      throw new Error("expected rejection");
    }
    expect(staleSnapshot.state.status).toBe("stale");
    expect(staleSnapshot.state.lastSeq).toBe(2);
  });

  test("rejects a mismatched protocol version without replacing the status", () => {
    const initial = status({ phase: "available", availableVersion: "2.0.0" });
    const started = accepted(applyUpdateEnvelope(EMPTY_UPDATE_PROJECTION, snapshot(1, initial)));
    const mismatched = applyUpdateEnvelope(
      started,
      envelope(2, { type: "status", status: status({ phase: "ready" }) }, IPC_PROTOCOL_VERSION + 1),
    );

    expect(rejected(mismatched)).toBe("protocol_version_mismatch");
    if (mismatched.accepted) {
      throw new Error("expected rejection");
    }
    expect(mismatched.state).toEqual({ status: "stale", lastSeq: 1, update: initial });
  });

  test("rejects unknown payload variants", () => {
    const started = accepted(applyUpdateEnvelope(EMPTY_UPDATE_PROJECTION, snapshot(1, status())));
    const unknown = applyUpdateEnvelope(started, envelope(2, { type: "progress" }));

    expect(rejected(unknown)).toBe("unknown_variant");
    if (unknown.accepted) {
      throw new Error("expected rejection");
    }
    expect(unknown.state.status).toBe("stale");
    expect(unknown.state.lastSeq).toBe(1);
  });

  test("rejects malformed envelopes", () => {
    const malformedEnvelopes: unknown[] = [
      null,
      "not an envelope",
      { seq: 1, emittedAtMs: 0, payload: { type: "snapshot", status: status() } },
      {
        protocolVersion: "1",
        seq: 1,
        emittedAtMs: 0,
        payload: { type: "snapshot", status: status() },
      },
      envelope(0, { type: "snapshot", status: status() }),
      envelope(1.5, { type: "snapshot", status: status() }),
      {
        protocolVersion: IPC_PROTOCOL_VERSION,
        seq: 1,
        emittedAtMs: Number.NaN,
        payload: { type: "snapshot", status: status() },
      },
      {
        protocolVersion: IPC_PROTOCOL_VERSION,
        seq: 1,
        emittedAtMs: Number.POSITIVE_INFINITY,
        payload: { type: "snapshot", status: status() },
      },
      envelope(1, null),
      envelope(1, { status: status() }),
      envelope(1, { type: 7 }),
    ];

    for (const raw of malformedEnvelopes) {
      const result = applyUpdateEnvelope(EMPTY_UPDATE_PROJECTION, raw);
      expect(rejected(result)).toBe("malformed_envelope");
      if (!result.accepted) {
        expect(result.state.status).toBe("stale");
      }
    }
  });

  test("rejects malformed status payloads", () => {
    const malformedStatuses: unknown[] = [
      null,
      "idle",
      { ...status(), phase: "paused" },
      { ...status(), currentVersion: 1 },
      { ...status(), currentVersion: undefined },
      { ...status(), availableVersion: 7 },
      { ...status(), releaseNotes: ["notes"] },
      { ...status(), releaseDate: undefined },
      { ...status(), downloadedBytes: -1 },
      { ...status(), downloadedBytes: 1.5 },
      { ...status(), downloadedBytes: Number.MAX_SAFE_INTEGER + 1 },
      { ...status(), downloadedBytes: "0" },
      { ...status(), totalBytes: -10 },
      { ...status(), totalBytes: 2.5 },
      { ...status(), totalBytes: undefined },
      { ...status(), error: "failed" },
      { ...status(), error: { code: "x", message_key: "y", details: null } },
      { ...status(), error: { code: 1, message_key: "y", details: {} } },
      { ...status(), error: { code: "x", message_key: 2, details: {} } },
      { ...status(), error: { code: "x", message_key: "y", details: { rule: 1 } } },
      { ...status(), error: { code: "x", message_key: "y", details: { rule: null } } },
    ];

    for (const entry of malformedStatuses) {
      const result = applyUpdateEnvelope(EMPTY_UPDATE_PROJECTION, snapshot(1, entry));
      expect(rejected(result)).toBe("malformed_payload");
      if (!result.accepted) {
        expect(result.state).toEqual({ status: "stale", lastSeq: 0, update: null });
      }
    }
  });

  test("reset keeps the last status while waiting for a fresh snapshot", () => {
    const initial = status({ phase: "downloading", downloadedBytes: 64, totalBytes: 128 });
    const started = accepted(applyUpdateEnvelope(EMPTY_UPDATE_PROJECTION, snapshot(1, initial)));

    expect(resetUpdateStream(started)).toEqual({
      status: "idle",
      lastSeq: 0,
      update: initial,
    });
  });
});
