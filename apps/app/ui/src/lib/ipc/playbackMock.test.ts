import { clearMocks } from "@tauri-apps/api/mocks";
import { afterEach, beforeEach, describe, expect, test, vi } from "vitest";

import type {
  EventEnvelope,
  PlaybackControlDto_Deserialize,
  PlaybackReportDto_Deserialize,
  PlaybackSnapshotDto_Serialize,
  PlaybackStreamEvent_Serialize,
  PlaybackTrackDto_Serialize,
} from "./bindings";
import {
  IPC_PROTOCOL_VERSION,
  addTorrent,
  playbackClose,
  playbackControl,
  playbackExternal,
  playbackOpen,
  playbackPlaylist,
  playbackReport,
  playbackState,
  playbackSurface,
  removeTorrent,
  subscribePlayback,
  type PlaybackSubscription,
} from "./index";
import { installMockIpc } from "./mock";

const HASH = "0000" + "a".repeat(36);
const OTHER_HASH = "0001" + "b".repeat(36);
const MISSING_HASH = "f".repeat(40);
const KIB = 1024;
const MIB = 1024 * KIB;
const PIECE = 256 * KIB;

interface SeedFile {
  readonly path: string;
  readonly length: number;
}

function seedBytes(infoHash: string, name: string, files: readonly SeedFile[]): number[] {
  const totalBytes = files.reduce((sum, file) => sum + file.length, 0);
  return [
    ...new TextEncoder().encode(
      JSON.stringify({
        mock: "swarm-created-torrent",
        infoHash,
        name,
        totalBytes,
        trackers: [],
        files,
      }),
    ),
  ];
}

async function addFixture(
  infoHash: string,
  files: readonly SeedFile[],
  name = "Show",
): Promise<void> {
  await addTorrent({
    sourceKind: "file",
    source: "",
    fileBytes: seedBytes(infoHash, name, files),
    trackers: [],
    forceStart: false,
  });
}

async function subscribe(): Promise<{
  subscription: PlaybackSubscription;
  events: EventEnvelope<PlaybackStreamEvent_Serialize>[];
}> {
  const events: EventEnvelope<PlaybackStreamEvent_Serialize>[] = [];
  const subscription = await subscribePlayback((envelope) => {
    events.push(envelope as EventEnvelope<PlaybackStreamEvent_Serialize>);
  });
  return { subscription, events };
}

function expectContiguous(events: readonly EventEnvelope<PlaybackStreamEvent_Serialize>[]): void {
  events.forEach((event, index) => {
    expect(event.protocolVersion).toBe(IPC_PROTOCOL_VERSION);
    expect(event.seq).toBe(index + 1);
  });
}

function changedSnapshots(
  events: readonly EventEnvelope<PlaybackStreamEvent_Serialize>[],
): (PlaybackSnapshotDto_Serialize | null)[] {
  const snapshots: (PlaybackSnapshotDto_Serialize | null)[] = [];
  for (const event of events) {
    if (event.payload.type === "changed") {
      snapshots.push(event.payload.snapshot);
    }
  }
  return snapshots;
}

function progressEvents(events: readonly EventEnvelope<PlaybackStreamEvent_Serialize>[]): number[] {
  const positions: number[] = [];
  for (const event of events) {
    if (event.payload.type === "progress") {
      positions.push(event.payload.progress.positionMs);
    }
  }
  return positions;
}

function track(overrides: Partial<PlaybackTrackDto_Serialize> = {}): PlaybackTrackDto_Serialize {
  return {
    id: "track-1",
    kind: "audio",
    label: "English",
    language: "en",
    codec: "aac",
    selected: false,
    supported: true,
    ...overrides,
  };
}

function report(
  overrides: Partial<PlaybackReportDto_Deserialize> = {},
): PlaybackReportDto_Deserialize {
  return {
    infoHash: HASH,
    fileIndex: 0,
    seekGeneration: 0,
    status: "playing",
    positionMs: 0,
    durationMs: 60_000,
    tracks: [],
    error: null,
    ...overrides,
  };
}

beforeEach(() => {
  vi.useFakeTimers();
  vi.setSystemTime(new Date("2026-01-01T00:00:00.000Z"));
  installMockIpc();
});

afterEach(() => {
  clearMocks();
  vi.clearAllTimers();
  vi.useRealTimers();
});

describe("mock playback subscription", () => {
  test("subscribes with an empty seq-1 snapshot and validates playlist lookups", async () => {
    const { subscription, events } = await subscribe();
    expect(subscription.snapshot).toBeNull();
    expect(events).toHaveLength(1);
    expect(events[0]).toMatchObject({
      protocolVersion: IPC_PROTOCOL_VERSION,
      seq: 1,
      payload: { type: "snapshot", snapshot: null },
    });
    expect(await playbackState()).toBeNull();

    await expect(playbackPlaylist("not-a-hash")).rejects.toMatchObject({
      code: "invalid_request",
      details: { field: "info_hash", rule: "invalid" },
    });
    await expect(playbackPlaylist(MISSING_HASH)).rejects.toMatchObject({
      code: "torrent_not_found",
      details: { info_hash: MISSING_HASH },
    });
  });

  test("lists playable media in natural order with stored resume state", async () => {
    await addFixture(HASH, [
      { path: "Show/Episode 10.mp4", length: 1_000 },
      { path: "Show/Episode 2.mp4", length: 1_000 },
      { path: "Show/Episode 1.mp4", length: 1_000 },
      { path: "Show/Episode 1.mp3", length: 1_000 },
      { path: "Show/Episode 3.MP4", length: 1_000 },
      { path: "Show/Episode 1.srt", length: 1_000 },
      { path: "Show/notes.txt", length: 1_000 },
      { path: "Show/Episode 2.mp4", length: 1_000 },
    ]);

    const entries = await playbackPlaylist(HASH.toUpperCase());
    expect(entries.map((entry) => entry.title)).toEqual([
      "Episode 1.mp3",
      "Episode 1.mp4",
      "Episode 2.mp4",
      "Episode 2.mp4",
      "Episode 3.MP4",
      "Episode 10.mp4",
    ]);
    expect(entries.map((entry) => entry.fileIndex)).toEqual([3, 2, 1, 7, 4, 0]);
    for (const entry of entries) {
      expect(entry).toMatchObject({
        infoHash: HASH,
        selected: false,
        positionMs: 0,
        durationMs: 0,
        watched: false,
        resumePositionMs: 0,
      });
    }
    expect(entries[2]?.path).toBe("Show/Episode 2.mp4");

    await expect(playbackPlaylist(MISSING_HASH)).rejects.toMatchObject({
      code: "torrent_not_found",
    });
  });
});

describe("mock playback open and close", () => {
  test("validates inputs before closing the active session and closes on inner failures", async () => {
    await addFixture(HASH, [
      { path: "Show/Episode 1.mp4", length: MIB },
      { path: "Show/notes.txt", length: 100 },
    ]);
    const { events } = await subscribe();

    await expect(playbackOpen("bad-hash", 0, true)).rejects.toMatchObject({
      details: { field: "info_hash", rule: "invalid" },
    });
    await expect(playbackOpen(HASH, 0, true)).resolves.toMatchObject({ fileIndex: 0 });
    expect(await playbackState()).not.toBeNull();

    const eventsBeforeInvalid = events.length;
    await expect(playbackOpen(HASH, -1, true)).rejects.toMatchObject({
      details: { field: "file_index", rule: "out_of_range" },
    });
    await expect(playbackOpen(HASH, 1.5, true)).rejects.toMatchObject({
      details: { field: "file_index", rule: "out_of_range" },
    });
    await expect(playbackOpen(HASH, 0, "yes" as unknown as boolean)).rejects.toMatchObject({
      details: { field: "autoplay", rule: "invalid" },
    });
    await expect(playbackOpen(MISSING_HASH, 0, true)).rejects.toMatchObject({
      code: "torrent_not_found",
    });
    expect(events).toHaveLength(eventsBeforeInvalid);
    expect(await playbackState()).toMatchObject({ fileIndex: 0, status: "loading" });

    await expect(playbackOpen(HASH, 1, true)).rejects.toMatchObject({
      code: "invalid_request",
      details: { field: "file_index", rule: "not_playable" },
    });
    expect(await playbackState()).toBeNull();
    expect(changedSnapshots(events).at(-1)).toBeNull();

    await expect(playbackOpen(HASH, 0, true)).resolves.toMatchObject({ fileIndex: 0 });
    await expect(playbackOpen(HASH, 99, true)).rejects.toMatchObject({
      code: "invalid_request",
      details: { field: "file_index", rule: "not_found" },
    });
    expect(await playbackState()).toBeNull();
    expect(changedSnapshots(events).at(-1)).toBeNull();
  });

  test("opens a tokenized Tier 1 snapshot, emits changes, and closes cleanly", async () => {
    await addFixture(HASH, [
      { path: "Show/Episode 1.mp4", length: 3 * MIB },
      { path: "Show/Episode 2.mkv", length: 4_000 },
    ]);
    const { events } = await subscribe();

    const opened = await playbackOpen(HASH.toUpperCase(), 0, true);
    const selected = opened.playlist.find((entry) => entry.selected);
    expect(selected).toMatchObject({
      fileIndex: 0,
      title: "Episode 1.mp4",
      path: "Show/Episode 1.mp4",
      selected: true,
    });
    expect(opened).toMatchObject({
      infoHash: HASH,
      fileIndex: 0,
      title: "Episode 1.mp4",
      path: "Show/Episode 1.mp4",
      streamUrl: "http://127.0.0.1:47831/stream/mock-token-1",
      contentType: "video/mp4",
      backend: "tier1",
      status: "loading",
      positionMs: 0,
      durationMs: 0,
      resumePositionMs: 0,
      seekGeneration: 0,
      autoplay: true,
      tracks: [],
      subtitles: [],
      error: null,
      watched: false,
      availability: {
        fileBytes: 3 * MIB,
        presentBytes: 0,
        complete: false,
        pieceLengthBytes: PIECE,
        positionByte: 0,
        positionPresent: false,
      },
    });
    expect(opened.playlist).toHaveLength(2);
    expect(opened.playlist.map((entry) => entry.title)).toEqual(["Episode 1.mp4", "Episode 2.mkv"]);
    expect(await playbackState()).toEqual(opened);

    expect(events).toHaveLength(3);
    expectContiguous(events);
    expect(events[1]?.payload).toMatchObject({ type: "changed", snapshot: opened });
    expect(events[2]?.payload).toMatchObject({
      type: "progress",
      progress: { infoHash: HASH, fileIndex: 0, positionMs: 0 },
    });

    const second = await subscribe();
    expect(second.subscription.snapshot).toEqual(opened);
    expect(second.events).toHaveLength(1);
    expect(second.events[0]?.seq).toBe(1);

    const next = await playbackOpen(HASH, 1, false);
    expect(next).toMatchObject({
      fileIndex: 1,
      title: "Episode 2.mkv",
      streamUrl: "http://127.0.0.1:47831/stream/mock-token-2",
      contentType: "video/x-matroska",
      autoplay: false,
    });
    expect(next.playlist.find((entry) => entry.selected)?.fileIndex).toBe(1);
    expectContiguous(events);

    await expect(playbackClose()).resolves.toBeUndefined();
    expect(await playbackState()).toBeNull();
    expect(changedSnapshots(events).at(-1)).toBeNull();
    const afterClose = events.length;
    await expect(playbackClose()).resolves.toBeUndefined();
    expect(events).toHaveLength(afterClose);
    expectContiguous(events);
  });
});

describe("mock playback availability and reports", () => {
  test("advances piece availability as downloads tick", async () => {
    await addFixture(HASH, [{ path: "Show/Episode 1.mp4", length: 8 * MIB }]);
    const { events } = await subscribe();
    const opened = await playbackOpen(HASH, 0, true);
    expect(opened.availability).toMatchObject({
      fileBytes: 8 * MIB,
      presentBytes: 0,
      complete: false,
      pieceLengthBytes: PIECE,
    });

    await vi.advanceTimersByTimeAsync(1_000);
    let current = await playbackState();
    expect(current?.availability).toMatchObject({
      presentBytes: 2 * MIB,
      complete: false,
      positionPresent: true,
    });
    expect(changedSnapshots(events).at(-1)?.availability.presentBytes).toBe(2 * MIB);

    await vi.advanceTimersByTimeAsync(1_000);
    current = await playbackState();
    expect(current?.availability).toMatchObject({
      presentBytes: 4 * MIB,
      complete: false,
    });

    await vi.advanceTimersByTimeAsync(2_000);
    current = await playbackState();
    expect(current?.availability).toMatchObject({
      presentBytes: 8 * MIB,
      complete: true,
    });
    expect(changedSnapshots(events).at(-1)?.availability.complete).toBe(true);
    expectContiguous(events);
  });

  test("validates report payloads before matching the active session", async () => {
    const invalidReport = (payload: unknown) =>
      playbackReport(payload as PlaybackReportDto_Deserialize);

    await expect(invalidReport(null)).rejects.toMatchObject({
      details: { field: "report", rule: "invalid" },
    });
    await expect(invalidReport({})).rejects.toMatchObject({
      details: { field: "tracks", rule: "invalid" },
    });
    await expect(
      invalidReport(report({ tracks: Array.from({ length: 257 }, () => track()) })),
    ).rejects.toMatchObject({ details: { field: "tracks", rule: "too_many" } });
    await expect(invalidReport(report({ status: "bogus" }))).rejects.toMatchObject({
      details: { field: "status", rule: "invalid" },
    });
    await expect(
      invalidReport(report({ tracks: [{ ...track(), kind: "bogus" }] })),
    ).rejects.toMatchObject({ details: { field: "tracks", rule: "invalid" } });
    await expect(
      invalidReport(
        report({
          error: { code: "x", unsupported: "no" } as unknown as {
            code: string;
            unsupported: boolean;
          },
        }),
      ),
    ).rejects.toMatchObject({ details: { field: "error", rule: "invalid" } });
    await expect(invalidReport(report({ fileIndex: -1 }))).rejects.toMatchObject({
      details: { field: "file_index", rule: "out_of_range" },
    });
    await expect(invalidReport(report({ seekGeneration: 1.5 }))).rejects.toMatchObject({
      details: { field: "seek_generation", rule: "out_of_range" },
    });
    await expect(invalidReport(report({ positionMs: -1 }))).rejects.toMatchObject({
      details: { field: "position_ms", rule: "out_of_range" },
    });
    await expect(invalidReport(report({ durationMs: -1 }))).rejects.toMatchObject({
      details: { field: "duration_ms", rule: "out_of_range" },
    });
    await expect(invalidReport(report({ infoHash: "bad" }))).rejects.toMatchObject({
      details: { field: "info_hash", rule: "invalid" },
    });

    await expect(playbackReport(report())).resolves.toBeNull();
  });

  test("ignores mismatched reports and sanitizes accepted tracks and errors", async () => {
    await addFixture(HASH, [
      { path: "Show/Episode 1.mp4", length: 1_000 },
      { path: "Show/Episode 2.mp4", length: 1_000 },
    ]);
    const { events } = await subscribe();
    await playbackOpen(HASH, 0, true);
    const before = events.length;

    await expect(playbackReport(report({ infoHash: OTHER_HASH }))).resolves.toBeNull();
    await expect(playbackReport(report({ fileIndex: 1 }))).resolves.toBeNull();
    await expect(playbackReport(report({ seekGeneration: 1 }))).resolves.toBeNull();
    await expect(
      playbackReport(report({ status: "paused", positionMs: 61_000, durationMs: 60_000 })),
    ).resolves.toBeNull();
    expect(events).toHaveLength(before);
    expect(await playbackState()).toMatchObject({ status: "loading", positionMs: 0 });

    const longLabel = "x".repeat(300);
    const accepted = await playbackReport(
      report({
        status: "playing",
        positionMs: 12_000,
        durationMs: 60_000,
        tracks: [
          track({
            id: "a1",
            label: `  Eng\u0007lish  ${longLabel}`,
            language: `e\u0001n${"l".repeat(40)}`,
            codec: `a\u0002ac${"c".repeat(80)}`,
            selected: true,
          }),
          track({ id: "", label: "empty id" }),
          track({ id: "bad\u0007id", label: "control id" }),
          track({ id: "z".repeat(129), label: "long id" }),
          track({
            id: "s1",
            kind: "subtitle",
            label: "Subtitles",
            language: null,
            codec: null,
            selected: false,
          }),
        ],
        error: { code: "  Unsupported!! 4\u0007", unsupported: true },
      }),
    );
    expect(accepted).not.toBeNull();
    const sanitizedTracks = accepted?.tracks ?? [];
    expect(sanitizedTracks).toHaveLength(2);
    expect(sanitizedTracks[0]).toEqual({
      id: "a1",
      kind: "audio",
      label: `  English  ${"x".repeat(256)}`.slice(0, 256),
      language: `en${"l".repeat(30)}`,
      codec: `aac${"c".repeat(61)}`,
      selected: true,
      supported: true,
    });
    expect(sanitizedTracks[1]).toMatchObject({
      id: "s1",
      kind: "subtitle",
      language: null,
      codec: null,
    });
    expect(accepted).toMatchObject({
      status: "playing",
      positionMs: 12_000,
      durationMs: 60_000,
      error: { code: "unsupported4", unsupported: true },
    });

    const unchangedEvents = events.length;
    const same = await playbackReport(
      report({
        status: "playing",
        positionMs: 12_000,
        durationMs: 60_000,
        tracks: sanitizedTracks,
        error: { code: "unsupported4", unsupported: true },
      }),
    );
    expect(same).toEqual(accepted);
    expect(changedSnapshots(events).length).toBe(
      changedSnapshots(events.slice(0, unchangedEvents)).length,
    );

    const sanitizedEmpty = await playbackReport(
      report({
        status: "error",
        positionMs: 12_000,
        durationMs: 60_000,
        tracks: sanitizedTracks,
        error: { code: "???", unsupported: false },
      }),
    );
    expect(sanitizedEmpty?.error).toEqual({ code: "unknown", unsupported: false });
    expectContiguous(events);
  });
});

describe("mock playback controls", () => {
  test("validates and applies play, pause, seek, audio, and subtitle intents", async () => {
    await addFixture(HASH, [{ path: "Show/Episode 1.mp4", length: 1_000 }]);
    const { events } = await subscribe();
    await playbackOpen(HASH, 0, false);
    await playbackReport(
      report({
        status: "paused",
        positionMs: 1_000,
        durationMs: 60_000,
        tracks: [
          track({ id: "a1", label: "English", selected: true }),
          track({ id: "a2", label: "French", language: "fr", selected: false }),
          track({ id: "s1", kind: "subtitle", label: "Embedded", selected: false }),
        ],
      }),
    );

    const played = await playbackControl({ type: "play" });
    expect(played).toMatchObject({ status: "playing", autoplay: true });
    const paused = await playbackControl({ type: "pause" });
    expect(paused).toMatchObject({ status: "paused", autoplay: false });

    const selectedAudio = await playbackControl({ type: "select_audio", trackId: "a2" });
    expect(
      selectedAudio.tracks
        .filter((entry) => entry.kind === "audio")
        .map((entry) => [entry.id, entry.selected]),
    ).toEqual([
      ["a1", false],
      ["a2", true],
    ]);
    const selectedSubtitle = await playbackControl({ type: "select_subtitle", trackId: "s1" });
    expect(selectedSubtitle.tracks.find((entry) => entry.kind === "subtitle")?.selected).toBe(true);
    const clearedSubtitle = await playbackControl({ type: "select_subtitle", trackId: null });
    expect(clearedSubtitle.tracks.find((entry) => entry.kind === "subtitle")?.selected).toBe(false);

    const sought = await playbackControl({ type: "seek", positionMs: 999_999 });
    expect(sought).toMatchObject({
      positionMs: 60_000,
      seekGeneration: 1,
      watched: true,
    });

    const invalidControl = (control: unknown) =>
      playbackControl(control as PlaybackControlDto_Deserialize);
    await expect(invalidControl(null)).rejects.toMatchObject({
      details: { field: "control", rule: "invalid" },
    });
    await expect(invalidControl({ type: "bogus" })).rejects.toMatchObject({
      details: { field: "control", rule: "invalid" },
    });
    await expect(invalidControl({ type: "seek", positionMs: -1 })).rejects.toMatchObject({
      details: { field: "position_ms", rule: "out_of_range" },
    });
    await expect(invalidControl({ type: "select_audio", trackId: 7 })).rejects.toMatchObject({
      details: { field: "track_id", rule: "invalid" },
    });
    await expect(invalidControl({ type: "select_audio", trackId: "" })).rejects.toMatchObject({
      details: { field: "track_id", rule: "empty" },
    });
    await expect(
      invalidControl({ type: "select_audio", trackId: "z".repeat(129) }),
    ).rejects.toMatchObject({ details: { field: "track_id", rule: "too_long" } });
    await expect(
      invalidControl({ type: "select_audio", trackId: "bad\u0007id" }),
    ).rejects.toMatchObject({ details: { field: "track_id", rule: "invalid_character" } });
    await expect(
      playbackControl({ type: "select_audio", trackId: "missing" }),
    ).rejects.toMatchObject({ details: { field: "track_id", rule: "unknown" } });
    await expect(playbackControl({ type: "select_audio", trackId: "s1" })).rejects.toMatchObject({
      details: { field: "track_id", rule: "unknown" },
    });
    await expect(
      playbackControl({ type: "select_subtitle", trackId: "missing" }),
    ).rejects.toMatchObject({ details: { field: "track_id", rule: "unknown" } });
    expect(await playbackState()).toMatchObject({
      seekGeneration: 1,
      positionMs: 60_000,
    });

    await playbackClose();
    await expect(playbackControl({ type: "play" })).rejects.toMatchObject({
      code: "playback_not_active",
      message_key: "error.playback.not_active",
      details: {},
    });
    expectContiguous(events);
  });

  test("throttles progress events while controls fold changed snapshots", async () => {
    await addFixture(HASH, [{ path: "Show/Episode 1.mp4", length: 1_000 }]);
    const { events } = await subscribe();
    await playbackOpen(HASH, 0, false);
    await vi.advanceTimersByTimeAsync(300);

    await playbackReport(report({ status: "playing", positionMs: 1_000, durationMs: 60_000 }));
    const afterFirst = progressEvents(events).length;
    expect(progressEvents(events).at(-1)).toBe(1_000);

    await playbackReport(report({ status: "playing", positionMs: 2_000, durationMs: 60_000 }));
    expect(progressEvents(events)).toHaveLength(afterFirst);
    const throttled = await playbackState();
    expect(throttled?.positionMs).toBe(2_000);

    const sought = await playbackControl({ type: "seek", positionMs: 9_000 });
    expect(sought.seekGeneration).toBe(1);
    expect(progressEvents(events).at(-1)).toBe(9_000);
    expectContiguous(events);
  });
});

describe("mock playback end and persistence", () => {
  test("ends a track, watches it, and advances autoplay to the next entry", async () => {
    await addFixture(HASH, [
      { path: "Show/Episode 1.mp4", length: 1_000 },
      { path: "Show/Episode 2.mp4", length: 1_000 },
    ]);
    const { events } = await subscribe();
    await playbackOpen(HASH, 0, true);
    await playbackReport(
      report({
        status: "playing",
        positionMs: 0,
        durationMs: 60_000,
        tracks: [track({ id: "a1", selected: true })],
      }),
    );

    const ended = await playbackReport(
      report({
        status: "ended",
        positionMs: 1_234,
        durationMs: 60_000,
        tracks: [track({ id: "a1", selected: true })],
      }),
    );
    expect(ended).toMatchObject({
      infoHash: HASH,
      fileIndex: 1,
      title: "Episode 2.mp4",
      status: "loading",
      positionMs: 0,
      durationMs: 0,
      autoplay: true,
      watched: false,
      tracks: [],
    });
    expect(ended?.streamUrl).toBe("http://127.0.0.1:47831/stream/mock-token-2");
    expect(ended?.playlist).toHaveLength(2);
    expect(ended?.playlist[0]).toMatchObject({
      fileIndex: 0,
      selected: false,
      positionMs: 60_000,
      durationMs: 60_000,
      watched: true,
      resumePositionMs: 0,
    });
    expect(ended?.playlist[1]).toMatchObject({
      fileIndex: 1,
      selected: true,
      positionMs: 0,
      durationMs: 0,
      watched: false,
      resumePositionMs: 0,
    });
    const changed = changedSnapshots(events);
    expect(
      changed.some((snapshot) => snapshot?.fileIndex === 0 && snapshot.status === "ended"),
    ).toBe(true);
    expect(await playbackState()).toEqual(ended);
    expectContiguous(events);

    const reopened = await playbackOpen(HASH, 0, false);
    expect(reopened).toMatchObject({
      fileIndex: 0,
      status: "loading",
      positionMs: 0,
      durationMs: 60_000,
      resumePositionMs: 0,
      watched: true,
    });
  });

  test("stops at the final entry after an ended report", async () => {
    await addFixture(HASH, [{ path: "Show/Episode 1.mp4", length: 1_000 }]);
    const { events } = await subscribe();
    await playbackOpen(HASH, 0, true);
    await playbackReport(report({ status: "playing", durationMs: 10_000 }));
    const endedBefore = changedSnapshots(events).length;
    const ended = await playbackReport(
      report({ status: "ended", positionMs: 9_000, durationMs: 10_000 }),
    );
    expect(ended).toMatchObject({
      fileIndex: 0,
      status: "ended",
      positionMs: 10_000,
      durationMs: 10_000,
      watched: true,
      autoplay: false,
    });
    expect(ended?.playlist[0]?.selected).toBe(true);
    expect(changedSnapshots(events).length).toBeGreaterThan(endedBefore);
  });

  test("advances playback on ticks, flips watched at 90 percent, and autoplays next", async () => {
    await addFixture(HASH, [
      { path: "Show/Episode 1.mp4", length: 1_000 },
      { path: "Show/Episode 2.mp4", length: 1_000 },
    ]);
    const { events } = await subscribe();
    await playbackOpen(HASH, 0, true);
    await playbackReport(report({ status: "playing", positionMs: 0, durationMs: 60_000 }));

    await vi.advanceTimersByTimeAsync(53_000);
    let current = await playbackState();
    expect(current).toMatchObject({
      fileIndex: 0,
      status: "playing",
      positionMs: 53_000,
      watched: false,
    });

    const changedBeforeWatch = changedSnapshots(events).length;
    await vi.advanceTimersByTimeAsync(1_000);
    current = await playbackState();
    expect(current).toMatchObject({ positionMs: 54_000, watched: true });
    expect(changedSnapshots(events).length).toBeGreaterThan(changedBeforeWatch);

    await vi.advanceTimersByTimeAsync(6_000);
    current = await playbackState();
    expect(current).toMatchObject({
      fileIndex: 1,
      status: "loading",
      positionMs: 0,
      autoplay: true,
      watched: false,
    });
    expect(current?.playlist[0]).toMatchObject({
      fileIndex: 0,
      watched: true,
      positionMs: 60_000,
      durationMs: 60_000,
      resumePositionMs: 0,
    });
    expectContiguous(events);
  });

  test("persists position on close, resumes it, and removes sessions with their torrent", async () => {
    await addFixture(HASH, [{ path: "Show/Episode 1.mp4", length: 1_000 }]);
    await addFixture(OTHER_HASH, [{ path: "Other/Episode 1.mp4", length: 1_000 }], "Other");
    const { events } = await subscribe();

    await playbackOpen(HASH, 0, false);
    await playbackReport(report({ status: "paused", positionMs: 5_000, durationMs: 60_000 }));
    await playbackClose();

    const resumed = await playbackOpen(HASH, 0, false);
    expect(resumed).toMatchObject({
      positionMs: 5_000,
      resumePositionMs: 5_000,
      durationMs: 60_000,
      watched: false,
    });
    expect(resumed.playlist[0]).toMatchObject({
      selected: true,
      positionMs: 5_000,
      durationMs: 60_000,
      resumePositionMs: 5_000,
      watched: false,
    });

    await removeTorrent(OTHER_HASH, false);
    expect(await playbackState()).not.toBeNull();

    const beforeRemove = events.length;
    await removeTorrent(HASH, false);
    expect(await playbackState()).toBeNull();
    expect(events.length).toBeGreaterThan(beforeRemove);
    expect(changedSnapshots(events).at(-1)).toBeNull();

    await addFixture(HASH, [{ path: "Show/Episode 1.mp4", length: 1_000 }]);
    const playlist = await playbackPlaylist(HASH);
    expect(playlist[0]).toMatchObject({
      positionMs: 0,
      durationMs: 0,
      watched: false,
      resumePositionMs: 0,
    });
    const reopened = await playbackOpen(HASH, 0, false);
    expect(reopened).toMatchObject({
      positionMs: 0,
      durationMs: 0,
      watched: false,
      resumePositionMs: 0,
    });
  });
});

describe("mock playback external handoff", () => {
  test("validates handoff arguments in order and requires an active stream session", async () => {
    await expect(playbackExternal("bad", -1, "bogus" as "stream")).rejects.toMatchObject({
      details: { field: "info_hash", rule: "invalid" },
    });
    await expect(playbackExternal(HASH, -1, "bogus" as "stream")).rejects.toMatchObject({
      details: { field: "source", rule: "invalid" },
    });
    await expect(playbackExternal(HASH, -1, "stream")).rejects.toMatchObject({
      details: { field: "file_index", rule: "out_of_range" },
    });
    await expect(playbackExternal(MISSING_HASH, 0, "stream")).rejects.toMatchObject({
      code: "torrent_not_found",
    });

    await addFixture(HASH, [
      { path: "Show/Episode 1.mp4", length: 1_000 },
      { path: "Show/Episode 2.mp4", length: 1_000 },
    ]);
    await expect(playbackExternal(HASH, 99, "stream")).rejects.toMatchObject({
      code: "invalid_request",
      details: { field: "file_index", rule: "not_found" },
    });
    await expect(playbackExternal(HASH, 0, "stream")).rejects.toMatchObject({
      code: "playback_not_active",
      message_key: "error.playback.not_active",
    });

    await playbackOpen(HASH, 1, true);
    await expect(playbackExternal(HASH, 0, "stream")).rejects.toMatchObject({
      code: "playback_not_active",
    });
    await expect(playbackExternal(HASH, 1, "stream")).resolves.toEqual({
      infoHash: HASH,
      fileIndex: 1,
      title: "Episode 2.mp4",
      targetKind: "loopback_url",
    });
  });

  test("accepts native surface rectangles and hides as no-ops in the mock", async () => {
    await expect(playbackSurface({ left: 0, top: 0, width: 640, height: 360 })).resolves.toBe(
      undefined,
    );
    await expect(playbackSurface(null)).resolves.toBeUndefined();
  });

  test("handles local files once their own pieces are complete and rejects zero-byte files", async () => {
    await addFixture(HASH, [
      { path: "Show/Episode 1.mp4", length: MIB },
      { path: "Show/Episode 2.mp4", length: 7 * MIB },
      { path: "Show/notes.txt", length: 100 },
      { path: "Show/empty.srt", length: 0 },
    ]);

    await expect(playbackExternal(HASH, 0, "local_file")).rejects.toMatchObject({
      code: "playback_external_rejected",
      message_key: "error.playback.external_rejected",
      details: { rule: "incomplete_file" },
    });

    await vi.advanceTimersByTimeAsync(1_000);
    await expect(playbackExternal(HASH, 0, "local_file")).resolves.toEqual({
      infoHash: HASH,
      fileIndex: 0,
      title: "Episode 1.mp4",
      targetKind: "local_file",
    });
    await expect(playbackExternal(HASH, 1, "local_file")).rejects.toMatchObject({
      code: "playback_external_rejected",
      details: { rule: "incomplete_file" },
    });
    await expect(playbackExternal(HASH, 2, "local_file")).rejects.toMatchObject({
      code: "playback_external_rejected",
      details: { rule: "incomplete_file" },
    });

    await vi.advanceTimersByTimeAsync(4_000);
    await expect(playbackExternal(HASH, 1, "local_file")).resolves.toMatchObject({
      fileIndex: 1,
      title: "Episode 2.mp4",
      targetKind: "local_file",
    });
    await expect(playbackExternal(HASH, 2, "local_file")).resolves.toEqual({
      infoHash: HASH,
      fileIndex: 2,
      title: "notes.txt",
      targetKind: "local_file",
    });
    await expect(playbackExternal(HASH, 3, "local_file")).rejects.toMatchObject({
      code: "playback_external_rejected",
      details: { rule: "incomplete_file" },
    });
  });
});

describe("mock playback sidecar subtitles", () => {
  test("detects complete matching sidecars and re-evaluates after download progress", async () => {
    await addFixture(HASH, [
      { path: "Show/Episode 1.srt", length: 100 },
      { path: "Show/Episode 1.en.vtt", length: 100 },
      { path: "Show/Episode 1.verylonglanguages.srt", length: 100 },
      { path: "Show/Episode 1.ja.ASS", length: 100 },
      { path: "Show/episode 1.fr.srt", length: 100 },
      { path: "Show/Episode 1.de.srt", length: 100 },
      { path: "Show/Episode 2.srt", length: 100 },
      { path: "Show/Episode 10.en.srt", length: 100 },
      { path: "Show/Episode 1.en.txt", length: 100 },
      { path: "Other/Episode 1.es.srt", length: 100 },
      { path: "Show/Episode 1.mp4", length: 6 * MIB },
      { path: "Show/Episode 1.zz.srt", length: 100 },
    ]);
    await vi.advanceTimersByTimeAsync(1_000);

    const opened = await playbackOpen(HASH, 10, true);
    expect(opened.status).toBe("loading");
    expect(opened.subtitles.map((entry) => entry.id)).toEqual([
      "sidecar-5",
      "sidecar-1",
      "sidecar-3",
      "sidecar-0",
      "sidecar-4",
    ]);
    expect(opened.subtitles.map((entry) => entry.label)).toEqual([
      "de",
      "en",
      "ja",
      "Episode 1.mp4",
      "fr",
    ]);
    expect(opened.subtitles.map((entry) => entry.language)).toEqual(["de", "en", "ja", null, "fr"]);
    expect(opened.subtitles.map((entry) => entry.selected)).toEqual([
      false,
      false,
      false,
      false,
      false,
    ]);
    expect(opened.subtitles.map((entry) => entry.url)).toEqual([
      "http://127.0.0.1:47831/subtitle/mock-token-2",
      "http://127.0.0.1:47831/subtitle/mock-token-3",
      "http://127.0.0.1:47831/subtitle/mock-token-4",
      "http://127.0.0.1:47831/subtitle/mock-token-5",
      "http://127.0.0.1:47831/subtitle/mock-token-6",
    ]);
    expect(opened.streamUrl).toBe("http://127.0.0.1:47831/stream/mock-token-1");

    await vi.advanceTimersByTimeAsync(3_000);
    const reopened = await playbackOpen(HASH, 10, true);
    expect(reopened.subtitles.map((entry) => entry.id)).toEqual([
      "sidecar-5",
      "sidecar-1",
      "sidecar-3",
      "sidecar-0",
      "sidecar-11",
      "sidecar-4",
    ]);
    expect(reopened.subtitles.find((entry) => entry.id === "sidecar-11")).toMatchObject({
      label: "zz",
      language: "zz",
      selected: false,
    });
    expect(reopened.streamUrl).toBe("http://127.0.0.1:47831/stream/mock-token-7");
  });

  test("caps detected sidecars at 16 candidates and skips oversized inputs", async () => {
    const languages = [
      "aa",
      "ab",
      "ac",
      "ad",
      "ae",
      "af",
      "ag",
      "ah",
      "ai",
      "aj",
      "ak",
      "al",
      "am",
      "an",
      "ao",
      "ap",
      "aq",
      "ar",
    ];
    const files: SeedFile[] = [
      { path: "Movie/film.mp4", length: 1_000 },
      { path: "Movie/film.000.srt", length: 4 * MIB + 1 },
      ...languages.map((language) => ({
        path: `Movie/film.${language}.srt`,
        length: 20,
      })),
    ];
    await addFixture(HASH, files, "Movie");
    await vi.advanceTimersByTimeAsync(3_000);

    const opened = await playbackOpen(HASH, 0, true);
    expect(opened.subtitles).toHaveLength(15);
    expect(opened.subtitles.map((entry) => entry.language)).toEqual(languages.slice(0, 15));
    expect(opened.subtitles.map((entry) => entry.label)).toEqual(languages.slice(0, 15));
    expect(opened.subtitles.some((entry) => entry.language === "000")).toBe(false);
    expect(opened.subtitles[0]?.url).toBe("http://127.0.0.1:47831/subtitle/mock-token-2");
    expect(opened.subtitles[14]?.url).toBe("http://127.0.0.1:47831/subtitle/mock-token-16");
  });
});
