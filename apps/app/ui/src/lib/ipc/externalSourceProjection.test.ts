import { describe, expect, test } from "vitest";

import { IPC_PROTOCOL_VERSION, type ExternalSourceDto_Serialize } from "./bindings";
import {
  EMPTY_EXTERNAL_SOURCE_PROJECTION,
  applyExternalSourceEnvelope,
  resetExternalSourceStream,
  type ExternalSourceEnvelopeResult,
  type ExternalSourceProjection,
} from "./externalSourceProjection";
import type { StreamRejection } from "./projection";

const MAGNET = "magnet:?xt=urn%3Abtih%3A" + "a".repeat(40);
const TORRENT_BYTES = [100, 101, 102];

function magnetSource(text = MAGNET): ExternalSourceDto_Serialize {
  return { kind: "magnet", text, fileName: null, fileBytes: null };
}

function fileSource(): ExternalSourceDto_Serialize {
  return { kind: "file", text: "", fileName: "example.torrent", fileBytes: TORRENT_BYTES };
}

function envelope(
  seq: number,
  payload: unknown,
  protocolVersion: number = IPC_PROTOCOL_VERSION,
): unknown {
  return { protocolVersion, seq, emittedAtMs: 1_798_425_600_000, payload };
}

function snapshot(seq: number, pending: unknown): unknown {
  return envelope(seq, { type: "snapshot", pending });
}

function source(seq: number, entry: unknown): unknown {
  return envelope(seq, { type: "source", source: entry });
}

function accepted(result: ExternalSourceEnvelopeResult): ExternalSourceProjection {
  if (!result.accepted) {
    throw new Error(`expected acceptance, got ${result.reason}`);
  }
  return result.state;
}

function rejected(result: ExternalSourceEnvelopeResult): StreamRejection {
  if (result.accepted) {
    throw new Error("expected rejection");
  }
  return result.reason;
}

describe("external-source snapshot + source projection", () => {
  test("accepts a snapshot and queues its pending sources", () => {
    const magnet = magnetSource();
    const file = fileSource();

    const started = accepted(
      applyExternalSourceEnvelope(EMPTY_EXTERNAL_SOURCE_PROJECTION, snapshot(1, [magnet, file])),
    );

    expect(started).toEqual({
      status: "current",
      lastSeq: 1,
      queue: [magnet, file],
    });
  });

  test("accepts contiguous live sources after a snapshot", () => {
    const started = accepted(
      applyExternalSourceEnvelope(EMPTY_EXTERNAL_SOURCE_PROJECTION, snapshot(1, [])),
    );
    const magnet = magnetSource();

    const second = accepted(applyExternalSourceEnvelope(started, source(2, magnet)));
    expect(second).toEqual({ status: "current", lastSeq: 2, queue: [magnet] });

    const file = fileSource();
    const third = accepted(applyExternalSourceEnvelope(second, source(3, file)));
    expect(third).toEqual({ status: "current", lastSeq: 3, queue: [magnet, file] });
  });

  test("appends snapshot pending sources after locally unconsumed ones", () => {
    const local = magnetSource("magnet:?xt=urn%3Abtih%3A" + "b".repeat(40));
    const started = accepted(
      applyExternalSourceEnvelope(EMPTY_EXTERNAL_SOURCE_PROJECTION, snapshot(1, [local])),
    );
    const queued = accepted(applyExternalSourceEnvelope(started, snapshot(5, [fileSource()])));

    expect(queued.queue.map((entry) => entry.kind)).toEqual(["magnet", "file"]);
    expect(queued.queue[0]).toEqual(local);
    expect(queued.lastSeq).toBe(5);
  });

  test("rejects a source before the first snapshot and recovers on a snapshot", () => {
    const early = applyExternalSourceEnvelope(
      EMPTY_EXTERNAL_SOURCE_PROJECTION,
      source(1, magnetSource()),
    );
    expect(rejected(early)).toBe("snapshot_required");
    if (early.accepted) {
      throw new Error("expected rejection");
    }
    expect(early.state).toEqual({ status: "stale", lastSeq: 0, queue: [] });

    const recovered = accepted(
      applyExternalSourceEnvelope(early.state, snapshot(1, [magnetSource()])),
    );
    expect(recovered.status).toBe("current");
    expect(recovered.queue).toHaveLength(1);
  });

  test("rejects a gap, keeps queued sources, and requires a snapshot to recover", () => {
    const queued = magnetSource();
    const started = accepted(
      applyExternalSourceEnvelope(EMPTY_EXTERNAL_SOURCE_PROJECTION, snapshot(1, [queued])),
    );

    const gapped = applyExternalSourceEnvelope(started, source(3, fileSource()));
    expect(rejected(gapped)).toBe("sequence_gap");
    if (gapped.accepted) {
      throw new Error("expected rejection");
    }
    expect(gapped.state).toEqual({ status: "stale", lastSeq: 1, queue: [queued] });

    // A live source at the next sequence is still refused while stale.
    const stale = applyExternalSourceEnvelope(gapped.state, source(2, fileSource()));
    expect(rejected(stale)).toBe("snapshot_required");
    if (stale.accepted) {
      throw new Error("expected rejection");
    }
    expect(stale.state.queue).toEqual([queued]);

    const recovered = accepted(
      applyExternalSourceEnvelope(stale.state, snapshot(4, [fileSource()])),
    );
    expect(recovered.status).toBe("current");
    expect(recovered.lastSeq).toBe(4);
    expect(recovered.queue[0]).toEqual(queued);
    expect(recovered.queue[1]?.kind).toBe("file");
  });

  test("rejects duplicate sources and stale snapshots as out of order", () => {
    const started = accepted(
      applyExternalSourceEnvelope(EMPTY_EXTERNAL_SOURCE_PROJECTION, snapshot(1, [])),
    );
    const second = accepted(applyExternalSourceEnvelope(started, source(2, magnetSource())));

    const duplicate = applyExternalSourceEnvelope(second, source(2, fileSource()));
    expect(rejected(duplicate)).toBe("out_of_order");
    if (duplicate.accepted) {
      throw new Error("expected rejection");
    }
    expect(duplicate.state.queue).toHaveLength(1);

    const staleSnapshot = applyExternalSourceEnvelope(duplicate.state, snapshot(2, []));
    expect(rejected(staleSnapshot)).toBe("out_of_order");
    if (staleSnapshot.accepted) {
      throw new Error("expected rejection");
    }
    expect(staleSnapshot.state.queue).toHaveLength(1);
    expect(staleSnapshot.state.status).toBe("stale");
  });

  test("rejects a mismatched protocol version without touching the projection", () => {
    const started = accepted(
      applyExternalSourceEnvelope(EMPTY_EXTERNAL_SOURCE_PROJECTION, snapshot(1, [magnetSource()])),
    );
    const mismatched = applyExternalSourceEnvelope(
      started,
      envelope(2, { type: "source", source: fileSource() }, IPC_PROTOCOL_VERSION + 1),
    );

    expect(rejected(mismatched)).toBe("protocol_version_mismatch");
    if (mismatched.accepted) {
      throw new Error("expected rejection");
    }
    expect(mismatched.state).toEqual({
      status: "stale",
      lastSeq: 1,
      queue: started.queue,
    });
  });

  test("rejects unknown payload variants", () => {
    const started = accepted(
      applyExternalSourceEnvelope(EMPTY_EXTERNAL_SOURCE_PROJECTION, snapshot(1, [])),
    );
    const unknown = applyExternalSourceEnvelope(started, envelope(2, { type: "clear" }));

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
      { seq: 1, emittedAtMs: 0, payload: { type: "snapshot", pending: [] } },
      {
        protocolVersion: "1",
        seq: 1,
        emittedAtMs: 0,
        payload: { type: "snapshot", pending: [] },
      },
      envelope(0, { type: "snapshot", pending: [] }),
      envelope(1.5, { type: "snapshot", pending: [] }),
      {
        protocolVersion: IPC_PROTOCOL_VERSION,
        seq: 1,
        emittedAtMs: Number.NaN,
        payload: { type: "snapshot", pending: [] },
      },
      {
        protocolVersion: IPC_PROTOCOL_VERSION,
        seq: 1,
        emittedAtMs: Number.POSITIVE_INFINITY,
        payload: { type: "snapshot", pending: [] },
      },
      envelope(1, null),
      envelope(1, { pending: [] }),
      envelope(1, { type: 7 }),
    ];

    for (const raw of malformedEnvelopes) {
      const result = applyExternalSourceEnvelope(EMPTY_EXTERNAL_SOURCE_PROJECTION, raw);
      expect(rejected(result)).toBe("malformed_envelope");
      if (!result.accepted) {
        expect(result.state.status).toBe("stale");
      }
    }
  });

  test("rejects malformed source payloads", () => {
    const malformedSources: unknown[] = [
      null,
      "magnet:?xt=urn:btih:...",
      { kind: "magnet", text: "   ", fileName: null, fileBytes: null },
      { kind: "magnet", text: MAGNET, fileName: "a.torrent", fileBytes: null },
      { kind: "magnet", text: MAGNET, fileName: null, fileBytes: TORRENT_BYTES },
      { kind: "file", text: "", fileName: "", fileBytes: TORRENT_BYTES },
      { kind: "file", text: "unexpected", fileName: "a.torrent", fileBytes: TORRENT_BYTES },
      { kind: "file", text: "", fileName: "a.torrent", fileBytes: [] },
      { kind: "file", text: "", fileName: "a.torrent", fileBytes: [256] },
      { kind: "file", text: "", fileName: "a.torrent", fileBytes: [1.5] },
      { kind: "file", text: "", fileName: "a.torrent", fileBytes: ["1"] },
      { kind: "url", text: "https://example.test/a.torrent", fileName: null, fileBytes: null },
    ];

    for (const entry of malformedSources) {
      const result = applyExternalSourceEnvelope(
        EMPTY_EXTERNAL_SOURCE_PROJECTION,
        snapshot(1, [entry]),
      );
      expect(rejected(result)).toBe("malformed_payload");
      if (!result.accepted) {
        expect(result.state.status).toBe("stale");
        expect(result.state.lastSeq).toBe(0);
      }
    }

    const started = accepted(
      applyExternalSourceEnvelope(EMPTY_EXTERNAL_SOURCE_PROJECTION, snapshot(1, [])),
    );
    for (const entry of malformedSources) {
      const result = applyExternalSourceEnvelope(started, source(2, entry));
      expect(rejected(result)).toBe("malformed_payload");
    }
    expect(
      rejected(
        applyExternalSourceEnvelope(started, envelope(2, { type: "snapshot", pending: "none" })),
      ),
    ).toBe("malformed_payload");
  });

  test("reset keeps unconsumed sources while waiting for a new snapshot", () => {
    const queued = magnetSource();
    const started = accepted(
      applyExternalSourceEnvelope(EMPTY_EXTERNAL_SOURCE_PROJECTION, snapshot(1, [queued])),
    );

    const reset = resetExternalSourceStream(started);
    expect(reset).toEqual({ status: "idle", lastSeq: 0, queue: [queued] });

    // The fresh channel's snapshot starts at seq 1 and appends after the kept source.
    const reconnected = accepted(applyExternalSourceEnvelope(reset, snapshot(1, [fileSource()])));
    expect(reconnected.queue[0]).toEqual(queued);
    expect(reconnected.queue[1]?.kind).toBe("file");
  });
});
