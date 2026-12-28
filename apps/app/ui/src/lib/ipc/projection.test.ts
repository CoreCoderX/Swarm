import { describe, expect, test } from "vitest";

import { IPC_PROTOCOL_VERSION } from "./bindings";
import {
  EMPTY_SAMPLE_PROJECTION,
  applySampleEnvelope,
  type EnvelopeResult,
  type SampleProjection,
  type StreamRejection,
} from "./projection";

function envelope(
  seq: number,
  payload: unknown,
  protocolVersion: number = IPC_PROTOCOL_VERSION,
): unknown {
  return { protocolVersion, seq, emittedAtMs: 1_798_425_600_000, payload };
}

function snapshot(seq: number, label: string, counter: number): unknown {
  return envelope(seq, { type: "snapshot", snapshot: { label, counter } });
}

function delta(seq: number, counterDelta: number): unknown {
  return envelope(seq, { type: "delta", delta: { counterDelta } });
}

function accepted(result: EnvelopeResult): SampleProjection {
  if (!result.accepted) {
    throw new Error(`expected acceptance, got ${result.reason}`);
  }
  return result.state;
}

function rejected(result: EnvelopeResult): StreamRejection {
  if (result.accepted) {
    throw new Error("expected rejection");
  }
  return result.reason;
}

describe("sample snapshot + delta projection", () => {
  test("accepts a snapshot and contiguous deltas", () => {
    const started = accepted(applySampleEnvelope(EMPTY_SAMPLE_PROJECTION, snapshot(1, "swarm", 0)));
    expect(started).toEqual({ status: "current", label: "swarm", counter: 0, lastSeq: 1 });

    const second = accepted(applySampleEnvelope(started, delta(2, 7)));
    expect(second).toEqual({ status: "current", label: "swarm", counter: 7, lastSeq: 2 });

    const third = accepted(applySampleEnvelope(second, delta(3, 5)));
    expect(third.counter).toBe(12);
    expect(third.lastSeq).toBe(3);
  });

  test("a snapshot replaces the projection even when it skips sequences", () => {
    const started = accepted(applySampleEnvelope(EMPTY_SAMPLE_PROJECTION, snapshot(1, "old", 0)));
    const applied = accepted(applySampleEnvelope(started, delta(2, 10)));
    const replaced = accepted(applySampleEnvelope(applied, snapshot(5, "new", 3)));
    expect(replaced).toEqual({ status: "current", label: "new", counter: 3, lastSeq: 5 });
  });

  test("rejects a delta before the first snapshot and recovers on a snapshot", () => {
    const early = applySampleEnvelope(EMPTY_SAMPLE_PROJECTION, delta(1, 5));
    expect(rejected(early)).toBe("snapshot_required");
    if (early.accepted) throw new Error("expected rejection");
    expect(early.state).toEqual({ status: "stale", label: null, counter: null, lastSeq: 0 });

    const recovered = accepted(applySampleEnvelope(early.state, snapshot(1, "swarm", 0)));
    expect(recovered).toEqual({ status: "current", label: "swarm", counter: 0, lastSeq: 1 });
  });

  test("rejects a gap, keeps the projection, and requires a snapshot to recover", () => {
    const started = accepted(applySampleEnvelope(EMPTY_SAMPLE_PROJECTION, snapshot(1, "swarm", 0)));
    const gapped = applySampleEnvelope(started, delta(3, 7));
    expect(rejected(gapped)).toBe("sequence_gap");
    if (gapped.accepted) throw new Error("expected rejection");
    expect(gapped.state).toEqual({ status: "stale", label: "swarm", counter: 0, lastSeq: 1 });

    // Even a delta at the next sequence is refused while stale: the stream
    // missed an event, so only a snapshot can repair the projection.
    const afterGap = applySampleEnvelope(gapped.state, delta(2, 7));
    expect(rejected(afterGap)).toBe("snapshot_required");
    if (afterGap.accepted) throw new Error("expected rejection");
    expect(afterGap.state).toEqual({ status: "stale", label: "swarm", counter: 0, lastSeq: 1 });

    const recovered = accepted(applySampleEnvelope(afterGap.state, snapshot(4, "swarm", 20)));
    expect(recovered).toEqual({ status: "current", label: "swarm", counter: 20, lastSeq: 4 });
  });

  test("rejects duplicate and out-of-order envelopes", () => {
    const started = accepted(applySampleEnvelope(EMPTY_SAMPLE_PROJECTION, snapshot(1, "swarm", 0)));
    const second = accepted(applySampleEnvelope(started, delta(2, 7)));
    const duplicate = applySampleEnvelope(second, delta(2, 7));
    expect(rejected(duplicate)).toBe("out_of_order");
    if (duplicate.accepted) throw new Error("expected rejection");
    expect(duplicate.state).toEqual({ status: "stale", label: "swarm", counter: 7, lastSeq: 2 });

    const staleSnapshot = applySampleEnvelope(duplicate.state, snapshot(2, "swarm", 99));
    expect(rejected(staleSnapshot)).toBe("out_of_order");
    if (staleSnapshot.accepted) throw new Error("expected rejection");
    expect(staleSnapshot.state.counter).toBe(7);
  });

  test("rejects a mismatched protocol version without touching the projection", () => {
    const started = accepted(applySampleEnvelope(EMPTY_SAMPLE_PROJECTION, snapshot(1, "swarm", 0)));
    const mismatched = applySampleEnvelope(
      started,
      envelope(2, { type: "delta", delta: { counterDelta: 7 } }, IPC_PROTOCOL_VERSION + 1),
    );
    expect(rejected(mismatched)).toBe("protocol_version_mismatch");
    if (mismatched.accepted) throw new Error("expected rejection");
    expect(mismatched.state).toEqual({ status: "stale", label: "swarm", counter: 0, lastSeq: 1 });
  });

  test("rejects an unknown payload variant and marks the projection stale", () => {
    const started = accepted(applySampleEnvelope(EMPTY_SAMPLE_PROJECTION, snapshot(1, "swarm", 0)));
    const unknown = applySampleEnvelope(started, envelope(2, { type: "progress", fraction: 0.5 }));
    expect(rejected(unknown)).toBe("unknown_variant");
    if (unknown.accepted) throw new Error("expected rejection");
    expect(unknown.state).toEqual({ status: "stale", label: "swarm", counter: 0, lastSeq: 1 });
  });

  test("rejects malformed envelopes and payloads", () => {
    expect(rejected(applySampleEnvelope(EMPTY_SAMPLE_PROJECTION, null))).toBe("malformed_envelope");
    expect(rejected(applySampleEnvelope(EMPTY_SAMPLE_PROJECTION, "not an envelope"))).toBe(
      "malformed_envelope",
    );
    expect(
      rejected(applySampleEnvelope(EMPTY_SAMPLE_PROJECTION, { protocolVersion: 1, seq: 1 })),
    ).toBe("malformed_envelope");
    expect(
      rejected(
        applySampleEnvelope(EMPTY_SAMPLE_PROJECTION, {
          protocolVersion: 1,
          seq: 0,
          emittedAtMs: 0,
          payload: { type: "snapshot", snapshot: { label: "swarm", counter: 0 } },
        }),
      ),
    ).toBe("malformed_envelope");
    expect(
      rejected(applySampleEnvelope(EMPTY_SAMPLE_PROJECTION, envelope(1, { type: "snapshot" }))),
    ).toBe("malformed_payload");
    expect(
      rejected(
        applySampleEnvelope(
          EMPTY_SAMPLE_PROJECTION,
          envelope(1, { type: "snapshot", snapshot: { label: "swarm", counter: -1 } }),
        ),
      ),
    ).toBe("malformed_payload");

    const started = accepted(applySampleEnvelope(EMPTY_SAMPLE_PROJECTION, snapshot(1, "swarm", 0)));
    expect(
      rejected(
        applySampleEnvelope(started, envelope(2, { type: "delta", delta: { counterDelta: -1 } })),
      ),
    ).toBe("malformed_payload");
    expect(
      rejected(
        applySampleEnvelope(started, envelope(2, { type: "delta", delta: { counterDelta: 1.5 } })),
      ),
    ).toBe("malformed_payload");
  });
});
