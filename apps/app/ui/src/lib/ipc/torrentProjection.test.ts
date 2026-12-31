import { describe, expect, test } from "vitest";

import { IPC_PROTOCOL_VERSION } from "./bindings";
import {
  EMPTY_TORRENT_PROJECTION,
  applyTorrentEnvelope,
  resetTorrentStream,
  type TorrentEnvelopeResult,
  type TorrentProjection,
} from "./torrentProjection";
import type { TorrentDto_Serialize } from "./bindings";

function row(overrides: Partial<TorrentDto_Serialize> = {}): TorrentDto_Serialize {
  return {
    infoHash: "a".repeat(40),
    name: "Ubuntu ISO",
    outputFolder: "/downloads",
    queuePosition: 0,
    state: "downloading",
    forceStart: false,
    totalBytes: 1000,
    progressBytes: 250,
    downloadedBytes: 300,
    uploadedBytes: 100,
    downloadSpeedBps: 100,
    uploadSpeedBps: 50,
    finished: false,
    progress: 25,
    ratio: 0.4,
    etaSeconds: 10,
    seedGoal: { ratio: null, timeMinutes: null, action: "pause" },
    seedGoalReached: false,
    labels: [],
    addedAtMs: 1,
    rateLimits: null,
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

function snapshot(seq: number, torrents: TorrentDto_Serialize[]): unknown {
  return envelope(seq, { type: "snapshot", snapshot: { torrents } });
}

function delta(seq: number, upserted: TorrentDto_Serialize[], removed: string[] = []): unknown {
  return envelope(seq, { type: "delta", delta: { upserted, removed } });
}

function accepted(result: TorrentEnvelopeResult): TorrentProjection {
  if (!result.accepted) {
    throw new Error(`expected acceptance, got ${result.reason}`);
  }
  return result.state;
}

function rejected(result: TorrentEnvelopeResult): string {
  if (result.accepted) {
    throw new Error("expected rejection");
  }
  return result.reason;
}

describe("core torrent snapshot + delta projection", () => {
  test("accepts a snapshot, sorts by queue position, and applies contiguous deltas", () => {
    const first = row({ infoHash: "1".repeat(40), queuePosition: 1, name: "Second" });
    const second = row({ infoHash: "2".repeat(40), queuePosition: 0, name: "First" });
    const rows = [first, second];
    let state = accepted(applyTorrentEnvelope(EMPTY_TORRENT_PROJECTION, snapshot(1, rows)));
    expect(state.status).toBe("current");
    expect(state.lastSeq).toBe(1);
    expect(state.rows.map((item) => item.name)).toEqual(["First", "Second"]);

    const updated = row({
      infoHash: "1".repeat(40),
      queuePosition: 1,
      name: "Second updated",
      state: "seeding",
    });
    const added = row({ infoHash: "3".repeat(40), queuePosition: 2, name: "Third" });
    state = accepted(applyTorrentEnvelope(state, delta(2, [updated, added], ["2".repeat(40)])));
    expect(state.status).toBe("current");
    expect(state.lastSeq).toBe(2);
    expect(state.rows.map((item) => item.name)).toEqual(["Second updated", "Third"]);
  });

  test("keeps the last rows on reconnect until a fresh snapshot replaces them", () => {
    const started = accepted(
      applyTorrentEnvelope(EMPTY_TORRENT_PROJECTION, snapshot(1, [row({ name: "Kept" })])),
    );
    const reset = resetTorrentStream(started);
    expect(reset).toEqual({ status: "idle", lastSeq: 0, rows: started.rows });
    // While idle, deltas are refused and a snapshot restores the stream.
    expect(rejected(applyTorrentEnvelope(reset, delta(1, [row()])))).toBe("snapshot_required");
    const fresh = accepted(applyTorrentEnvelope(reset, snapshot(1, [row({ name: "Fresh" })])));
    expect(fresh.rows.map((item) => item.name)).toEqual(["Fresh"]);
  });

  test("reuses untouched row identities for stat-only upserts and empty deltas", () => {
    const first = row({ infoHash: "1".repeat(40), queuePosition: 0, name: "First" });
    const second = row({ infoHash: "2".repeat(40), queuePosition: 1, name: "Second" });
    const third = row({ infoHash: "3".repeat(40), queuePosition: 2, name: "Third" });
    let state = accepted(
      applyTorrentEnvelope(EMPTY_TORRENT_PROJECTION, snapshot(1, [first, second, third])),
    );
    const initialRows = state.rows;

    const statsOnly = row({
      infoHash: "2".repeat(40),
      queuePosition: 1,
      name: "Second",
      progressBytes: 500,
      downloadSpeedBps: 250,
    });
    state = accepted(applyTorrentEnvelope(state, delta(2, [statsOnly])));
    expect(state.lastSeq).toBe(2);
    expect(state.rows[0]).toBe(initialRows[0]);
    expect(state.rows[2]).toBe(initialRows[2]);
    expect(state.rows[1]).toBe(statsOnly);
    expect(state.rows[1]?.progressBytes).toBe(500);

    const sameRows = state.rows;
    state = accepted(applyTorrentEnvelope(state, delta(3, [])));
    expect(state.lastSeq).toBe(3);
    expect(state.rows).toBe(sameRows);
  });

  test("falls back to full reorder when a delta changes positions or membership", () => {
    const first = row({ infoHash: "1".repeat(40), queuePosition: 0, name: "First" });
    const second = row({ infoHash: "2".repeat(40), queuePosition: 1, name: "Second" });
    const initial = accepted(
      applyTorrentEnvelope(EMPTY_TORRENT_PROJECTION, snapshot(1, [first, second])),
    );

    const reordered = row({ infoHash: "1".repeat(40), queuePosition: 2, name: "First" });
    const moved = accepted(applyTorrentEnvelope(initial, delta(2, [reordered])));
    expect(moved.rows.map((item) => item.infoHash)).toEqual(["2".repeat(40), "1".repeat(40)]);

    const added = row({ infoHash: "3".repeat(40), queuePosition: 1, name: "Third" });
    const shifted = row({ infoHash: "2".repeat(40), queuePosition: 2, name: "Second" });
    const inserted = accepted(applyTorrentEnvelope(initial, delta(2, [added, shifted])));
    expect(inserted.rows.map((item) => item.name)).toEqual(["First", "Third", "Second"]);

    const removed = accepted(applyTorrentEnvelope(initial, delta(2, [], ["1".repeat(40)])));
    expect(removed.rows.map((item) => item.name)).toEqual(["Second"]);
  });

  test("rejects malformed envelopes and payloads while keeping rows", () => {
    const state = accepted(applyTorrentEnvelope(EMPTY_TORRENT_PROJECTION, snapshot(1, [row()])));
    expect(rejected(applyTorrentEnvelope(state, null))).toBe("malformed_envelope");
    expect(rejected(applyTorrentEnvelope(state, envelope(2, null, 999)))).toBe(
      "protocol_version_mismatch",
    );
    expect(
      rejected(applyTorrentEnvelope(state, { ...(envelope(2, null) as object), seq: 0 })),
    ).toBe("malformed_envelope");
    const badPayload = applyTorrentEnvelope(state, envelope(2, { type: "snapshot", snapshot: {} }));
    expect(rejected(badPayload)).toBe("malformed_payload");
    if (!badPayload.accepted) {
      expect(badPayload.state.status).toBe("stale");
      expect(badPayload.state.rows).toEqual(state.rows);
    }
    const badRow = applyTorrentEnvelope(
      state,
      envelope(2, {
        type: "delta",
        delta: { upserted: [{ ...row(), etaSeconds: "soon" }], removed: [] },
      }),
    );
    expect(rejected(badRow)).toBe("malformed_payload");
  });

  test("rejects sequence gaps, out-of-order envelopes, and deltas without a snapshot", () => {
    const started = accepted(applyTorrentEnvelope(EMPTY_TORRENT_PROJECTION, snapshot(2, [row()])));
    expect(rejected(applyTorrentEnvelope(started, delta(4, [row()])))).toBe("sequence_gap");
    const stale = applyTorrentEnvelope(started, delta(4, [row()]));
    if (stale.accepted) {
      throw new Error("expected stale projection");
    }
    expect(stale.state.status).toBe("stale");
    // Once stale, even the next sequence number is refused.
    expect(rejected(applyTorrentEnvelope(stale.state, delta(3, [row()])))).toBe(
      "snapshot_required",
    );
    expect(rejected(applyTorrentEnvelope(started, delta(2, [row()])))).toBe("out_of_order");
    expect(rejected(applyTorrentEnvelope(started, snapshot(2, [row()])))).toBe("out_of_order");

    const early = applyTorrentEnvelope(EMPTY_TORRENT_PROJECTION, delta(1, [row()]));
    expect(rejected(early)).toBe("snapshot_required");
    const recovered = accepted(applyTorrentEnvelope(early.state, snapshot(1, [row()])));
    expect(recovered.status).toBe("current");
    expect(recovered.lastSeq).toBe(1);
  });

  test("rejects malformed row fields in snapshots and deltas", () => {
    const cases: unknown[] = [
      { ...row(), infoHash: "" },
      { ...row(), totalBytes: -1 },
      { ...row(), progressBytes: 1.5 },
      { ...row(), downloadSpeedBps: Number.NaN },
      { ...row(), etaSeconds: -5 },
      { ...row(), etaSeconds: undefined },
      { ...row(), seedGoal: null },
      { ...row(), labels: [1] },
      { ...row(), rateLimits: { downloadBps: 1 } },
    ];
    for (const candidate of cases) {
      const result = applyTorrentEnvelope(
        EMPTY_TORRENT_PROJECTION,
        snapshot(1, [candidate as TorrentDto_Serialize]),
      );
      expect(rejected(result), JSON.stringify(candidate)).toBe("malformed_payload");
    }
  });
});
