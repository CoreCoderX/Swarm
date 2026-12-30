import { afterEach, beforeEach, describe, expect, test, vi, type Mock } from "vitest";

import {
  IPC_PROTOCOL_VERSION,
  type AppError,
  type ExternalHandoffDto,
  type PlaybackAvailabilityDto,
  type PlaybackPlaylistEntryDto,
  type PlaybackProgressDto,
  type PlaybackSnapshotDto_Serialize,
  type PlaybackSubscription,
} from "#lib/ipc/index.ts";

import { PlaybackStore, type PlaybackApi } from "./playback.svelte.ts";

const HASH = "a".repeat(40);

function availability(overrides: Partial<PlaybackAvailabilityDto> = {}): PlaybackAvailabilityDto {
  return {
    fileBytes: 1_000,
    presentBytes: 0,
    complete: false,
    pieceLengthBytes: 256,
    positionByte: 0,
    positionPresent: false,
    ...overrides,
  };
}

function snapshot(
  overrides: Partial<PlaybackSnapshotDto_Serialize> = {},
): PlaybackSnapshotDto_Serialize {
  return {
    infoHash: HASH,
    fileIndex: 0,
    title: "Episode 1.mp4",
    path: "Show/Episode 1.mp4",
    streamUrl: "http://127.0.0.1:47831/stream/token",
    contentType: "video/mp4",
    backend: "tier1",
    status: "playing",
    positionMs: 5_000,
    durationMs: 60_000,
    resumePositionMs: 0,
    seekGeneration: 1,
    autoplay: true,
    tracks: [],
    subtitles: [],
    playlist: [],
    error: null,
    watched: false,
    availability: availability(),
    ...overrides,
  };
}

function playlistEntry(
  overrides: Partial<PlaybackPlaylistEntryDto> = {},
): PlaybackPlaylistEntryDto {
  return {
    infoHash: HASH,
    fileIndex: 0,
    title: "Episode 1.mp4",
    path: "Show/Episode 1.mp4",
    lengthBytes: 1_000,
    selected: false,
    positionMs: 0,
    durationMs: 0,
    watched: false,
    resumePositionMs: 0,
    ...overrides,
  };
}

function envelope(
  seq: number,
  payload: unknown,
  protocolVersion: number = IPC_PROTOCOL_VERSION,
): unknown {
  return {
    protocolVersion,
    seq,
    emittedAtMs: 1_798_425_600_000,
    payload,
  };
}

function changedPayload(value: PlaybackSnapshotDto_Serialize | null): unknown {
  return { type: "changed", snapshot: value, atMs: 1_798_425_600_000 };
}

function progress(value: PlaybackProgressDto): PlaybackProgressDto {
  return value;
}

function progressPayload(value: unknown, atMs: unknown = 1_798_425_600_000): unknown {
  return { type: "progress", progress: value, atMs };
}

interface SubscribeHarness {
  readonly subscribe: Mock<PlaybackApi["subscribePlayback"]>;
  readonly handlers: Array<(envelope: unknown) => void>;
  readonly close: Mock<() => void>;
}

function subscribeHarness(initial: PlaybackSnapshotDto_Serialize | null = null): SubscribeHarness {
  const handlers: Array<(envelope: unknown) => void> = [];
  const close = vi.fn<() => void>();
  const subscribe = vi.fn<PlaybackApi["subscribePlayback"]>((handler) => {
    handlers.push(handler);
    return Promise.resolve({ snapshot: initial, close });
  });
  return { subscribe, handlers, close };
}

function api(overrides: Partial<PlaybackApi> = {}): PlaybackApi {
  return {
    subscribePlayback: vi.fn(() =>
      Promise.resolve({ snapshot: null, close: vi.fn() } satisfies PlaybackSubscription),
    ),
    playbackPlaylist: vi.fn(() => Promise.resolve([])),
    playbackOpen: vi.fn(() => Promise.resolve(snapshot())),
    playbackClose: vi.fn(() => Promise.resolve()),
    playbackControl: vi.fn(() => Promise.resolve(snapshot())),
    playbackReport: vi.fn(() => Promise.resolve(null)),
    playbackExternal: vi.fn(() =>
      Promise.resolve({
        infoHash: HASH,
        fileIndex: 0,
        title: "Episode 1.mp4",
        targetKind: "loopback_url",
      } satisfies ExternalHandoffDto),
    ),
    playbackSurface: vi.fn(() => Promise.resolve()),
    ...overrides,
  };
}

const typedError: AppError = {
  code: "playback_not_active",
  message_key: "error.playback.not_active",
  details: {},
};

beforeEach(() => {
  vi.useFakeTimers();
});

afterEach(() => {
  vi.useRealTimers();
});

describe("PlaybackStore stream", () => {
  test("applies the initial returned snapshot and contiguous channel updates", async () => {
    const initial = snapshot({ status: "loading", seekGeneration: 0, positionMs: 0 });
    const harness = subscribeHarness(initial);
    const store = new PlaybackStore({ subscribe: harness.subscribe, reportError: vi.fn() });

    await store.start();
    expect(store.snapshot).toEqual(initial);
    expect(harness.subscribe).toHaveBeenCalledTimes(1);

    const first = snapshot({ status: "ready", positionMs: 1_000 });
    harness.handlers[0]?.(envelope(1, { type: "snapshot", snapshot: first }));
    expect(store.snapshot).toEqual(first);
    expect(store.stale).toBe(false);

    const second = snapshot({ status: "paused", positionMs: 2_000 });
    harness.handlers[0]?.(envelope(2, changedPayload(second)));
    expect(store.snapshot).toEqual(second);

    harness.handlers[0]?.(
      envelope(
        3,
        progressPayload(
          progress({
            infoHash: HASH,
            fileIndex: 0,
            status: "playing",
            positionMs: 3_000,
            durationMs: 60_000,
            availability: availability({ presentBytes: 500, complete: true }),
            seekGeneration: 1,
            watched: true,
          }),
        ),
      ),
    );
    expect(store.snapshot).toMatchObject({
      status: "playing",
      positionMs: 3_000,
      watched: true,
      availability: { presentBytes: 500, complete: true },
      title: first.title,
      streamUrl: first.streamUrl,
    });
    expect(store.stale).toBe(false);
    store.stop();
  });

  test("ignores progress for another file, hash, or seek generation", async () => {
    const harness = subscribeHarness(null);
    const store = new PlaybackStore({
      subscribe: harness.subscribe,
      reportError: vi.fn(),
    });
    await store.start();
    const base = snapshot({ status: "playing", positionMs: 5_000, seekGeneration: 2 });
    harness.handlers[0]?.(envelope(1, { type: "snapshot", snapshot: base }));

    const mismatched: PlaybackProgressDto[] = [
      {
        infoHash: "b".repeat(40),
        fileIndex: 0,
        status: "paused",
        positionMs: 1,
        durationMs: 60_000,
        availability: availability(),
        seekGeneration: 2,
        watched: false,
      },
      {
        infoHash: HASH,
        fileIndex: 1,
        status: "paused",
        positionMs: 1,
        durationMs: 60_000,
        availability: availability(),
        seekGeneration: 2,
        watched: false,
      },
      {
        infoHash: HASH,
        fileIndex: 0,
        status: "paused",
        positionMs: 1,
        durationMs: 60_000,
        availability: availability(),
        seekGeneration: 1,
        watched: false,
      },
    ];
    mismatched.forEach((value, index) => {
      harness.handlers[0]?.(envelope(index + 2, progressPayload(value)));
    });
    expect(store.snapshot).toEqual(base);
    expect(store.stale).toBe(false);
    store.stop();
  });

  test("rejects a protocol mismatch, closes the subscription, and reconnects after the delay", async () => {
    const handlers: Array<(envelope: unknown) => void> = [];
    const closes: Array<Mock<() => void>> = [];
    const subscribe = vi.fn<PlaybackApi["subscribePlayback"]>((handler) => {
      handlers.push(handler);
      const close = vi.fn<() => void>();
      closes.push(close);
      return Promise.resolve({ snapshot: null, close });
    });
    const store = new PlaybackStore({
      subscribe,
      reportError: vi.fn(),
      reconnectDelayMs: 25,
    });
    await store.start();
    const initial = snapshot();
    handlers[0]?.(envelope(1, { type: "snapshot", snapshot: initial }));
    expect(store.snapshot).toEqual(initial);

    handlers[0]?.(envelope(2, changedPayload(null), IPC_PROTOCOL_VERSION + 1));
    expect(store.stale).toBe(true);
    expect(closes[0]).toHaveBeenCalledTimes(1);
    expect(store.snapshot).toEqual(initial);

    // Late envelopes on the failed connection are ignored.
    handlers[0]?.(envelope(1, { type: "snapshot", snapshot: null }));
    expect(store.snapshot).toEqual(initial);

    await vi.advanceTimersByTimeAsync(24);
    expect(subscribe).toHaveBeenCalledTimes(1);
    await vi.advanceTimersByTimeAsync(1);
    expect(subscribe).toHaveBeenCalledTimes(2);

    const recovered = snapshot({ status: "paused", positionMs: 100 });
    handlers[1]?.(envelope(1, { type: "snapshot", snapshot: recovered }));
    expect(store.stale).toBe(false);
    expect(store.snapshot).toEqual(recovered);
    store.stop();
  });

  test("rejects sequence gaps and non-snapshot first envelopes", async () => {
    for (const bad of [
      envelope(2, changedPayload(null)),
      envelope(1, { type: "changed", snapshot: null, atMs: 1 }),
      envelope(0, { type: "snapshot", snapshot: null }),
      envelope(1, { type: "unknown" }),
      envelope(1, { type: "changed", snapshot: null }),
    ]) {
      const harness = subscribeHarness(null);
      const store = new PlaybackStore({
        subscribe: harness.subscribe,
        reportError: vi.fn(),
        reconnectDelayMs: 1_000,
      });
      await store.start();
      harness.handlers[0]?.(bad);
      expect(store.stale).toBe(true);
      expect(harness.close).toHaveBeenCalledTimes(1);
      store.stop();
    }
  });

  test("rejects an invalid snapshot or progress shape and drops the connection", async () => {
    const invalidSnapshots: unknown[] = [
      { ...snapshot(), fileIndex: -1 },
      { ...snapshot(), status: undefined },
      { ...snapshot(), tracks: [{ id: "a", kind: "audio" }] },
      { ...snapshot(), error: { code: "x", unsupported: "yes" } },
      { ...snapshot(), availability: { ...availability(), complete: 1 } },
      { ...snapshot(), subtitles: [{ id: "s" }] },
      { ...snapshot(), playlist: [{ ...playlistEntry(), fileIndex: 1.5 }] },
      "not a snapshot",
    ];
    for (const invalid of invalidSnapshots) {
      const harness = subscribeHarness(null);
      const store = new PlaybackStore({
        subscribe: harness.subscribe,
        reportError: vi.fn(),
        reconnectDelayMs: 1_000,
      });
      await store.start();
      harness.handlers[0]?.(envelope(1, { type: "snapshot", snapshot: invalid }));
      expect(store.stale).toBe(true);
      store.stop();
    }

    const badProgress: unknown[] = [
      progressPayload(
        progress({
          infoHash: HASH,
          fileIndex: 0,
          status: "playing",
          positionMs: 1,
          durationMs: 2,
          availability: availability(),
          seekGeneration: 0,
          watched: false,
        }),
        "later",
      ),
      progressPayload({ infoHash: HASH }),
    ];
    for (const payload of badProgress) {
      const harness = subscribeHarness(null);
      const store = new PlaybackStore({
        subscribe: harness.subscribe,
        reportError: vi.fn(),
        reconnectDelayMs: 1_000,
      });
      await store.start();
      harness.handlers[0]?.(envelope(1, { type: "snapshot", snapshot: null }));
      harness.handlers[0]?.(envelope(2, payload));
      expect(store.stale).toBe(true);
      store.stop();
    }
  });

  test("rejects a second snapshot after the initial sequence", async () => {
    const harness = subscribeHarness(null);
    const store = new PlaybackStore({
      subscribe: harness.subscribe,
      reportError: vi.fn(),
      reconnectDelayMs: 1_000,
    });
    await store.start();
    harness.handlers[0]?.(envelope(1, { type: "snapshot", snapshot: null }));
    harness.handlers[0]?.(envelope(2, { type: "snapshot", snapshot: snapshot() }));
    expect(store.stale).toBe(true);
    expect(store.snapshot).toBeNull();
    store.stop();
  });

  test("ignores an invalid returned snapshot while the channel copy still applies", async () => {
    const harness = subscribeHarness({ bad: true } as unknown as PlaybackSnapshotDto_Serialize);
    const store = new PlaybackStore({
      subscribe: harness.subscribe,
      reportError: vi.fn(),
    });
    await store.start();
    expect(store.snapshot).toBeNull();
    const valid = snapshot({ status: "loading", seekGeneration: 0 });
    harness.handlers[0]?.(envelope(1, { type: "snapshot", snapshot: valid }));
    expect(store.snapshot).toEqual(valid);
    store.stop();
  });

  test("start is idempotent and stop resets sequence tracking", async () => {
    const harness = subscribeHarness(null);
    const store = new PlaybackStore({ subscribe: harness.subscribe, reportError: vi.fn() });
    await store.start();
    await store.start();
    expect(harness.subscribe).toHaveBeenCalledTimes(1);
    harness.handlers[0]?.(envelope(1, { type: "snapshot", snapshot: snapshot() }));
    expect(store.snapshot).not.toBeNull();

    store.stop();
    expect(harness.close).toHaveBeenCalledTimes(1);
    expect(store.snapshot).toBeNull();
    expect(store.stale).toBe(false);

    await store.start();
    expect(harness.subscribe).toHaveBeenCalledTimes(2);
    // Sequence tracking reset: a new snapshot at seq 1 is accepted.
    harness.handlers[1]?.(envelope(1, { type: "snapshot", snapshot: null }));
    expect(store.snapshot).toBeNull();
    expect(store.stale).toBe(false);
    store.stop();
  });

  test("reports connect failures only for the current connection", async () => {
    const reportError = vi.fn();
    const subscribe = vi.fn(() => Promise.reject(new Error("boom")));
    const store = new PlaybackStore({ subscribe, reportError });
    await store.start();
    expect(reportError).toHaveBeenCalledTimes(1);
    expect(reportError).toHaveBeenCalledWith({
      code: "ipc_unavailable",
      message_key: "error.ipc.unavailable",
      details: {},
    });

    const pending: Array<{
      resolve: (value: PlaybackSubscription) => void;
      reject: (error: unknown) => void;
    }> = [];
    const deferredStore = new PlaybackStore({
      subscribe: vi.fn(
        () =>
          new Promise<PlaybackSubscription>((resolve, reject) => {
            pending.push({ resolve, reject });
          }),
      ),
      reportError,
    });
    const startPromise = deferredStore.start();
    deferredStore.stop();
    pending[0]?.reject(new Error("late"));
    await startPromise;
    expect(reportError).toHaveBeenCalledTimes(1);
  });

  test("closes a subscription that resolves after stop", async () => {
    const pending: Array<{
      resolve: (value: PlaybackSubscription) => void;
    }> = [];
    const subscribe = vi.fn(
      () =>
        new Promise<PlaybackSubscription>((resolve) => {
          pending.push({ resolve });
        }),
    );
    const store = new PlaybackStore({ subscribe, reportError: vi.fn() });
    const startPromise = store.start();
    store.stop();
    const close = vi.fn();
    pending[0]?.resolve({ snapshot: snapshot(), close });
    await startPromise;
    expect(close).toHaveBeenCalledTimes(1);
    expect(store.snapshot).toBeNull();
  });
});

describe("PlaybackStore commands", () => {
  test("playlist returns entries and reports failures", async () => {
    const entry = playlistEntry({ selected: true });
    const apiMock = api({
      playbackPlaylist: vi
        .fn()
        .mockResolvedValueOnce([entry])
        .mockRejectedValueOnce(typedError)
        .mockRejectedValueOnce(new Error("transport")),
    });
    const reportError = vi.fn();
    const store = new PlaybackStore({ api: apiMock, reportError });

    await expect(store.playlist(HASH)).resolves.toEqual([entry]);
    expect(apiMock.playbackPlaylist).toHaveBeenCalledWith(HASH);
    expect(reportError).not.toHaveBeenCalled();

    await expect(store.playlist(HASH)).resolves.toBeNull();
    expect(reportError).toHaveBeenCalledWith(typedError);

    await expect(store.playlist(HASH)).resolves.toBeNull();
    expect(reportError).toHaveBeenLastCalledWith({
      code: "ipc_unavailable",
      message_key: "error.ipc.unavailable",
      details: {},
    });
  });

  test("open folds snapshots and leaves state intact on failure", async () => {
    const first = snapshot({ status: "loading", seekGeneration: 0 });
    const opened = snapshot({ status: "ready", title: "Episode 2.mp4" });
    const apiMock = api({
      playbackOpen: vi.fn().mockResolvedValueOnce(opened).mockRejectedValueOnce(typedError),
    });
    const reportError = vi.fn();
    const store = new PlaybackStore({ api: apiMock, reportError });
    store.snapshot = first;

    await expect(store.open(HASH, 1, true)).resolves.toEqual(opened);
    expect(apiMock.playbackOpen).toHaveBeenCalledWith(HASH, 1, true);
    expect(store.snapshot).toEqual(opened);

    await expect(store.open(HASH, 2, false)).resolves.toBeNull();
    expect(reportError).toHaveBeenCalledWith(typedError);
    expect(store.snapshot).toEqual(opened);
  });

  test("close clears the snapshot only after the command succeeds", async () => {
    const apiMock = api({
      playbackClose: vi.fn(),
    });
    const reportError = vi.fn();
    const store = new PlaybackStore({ api: apiMock, reportError });
    store.snapshot = snapshot();
    const closeMock = vi.mocked(apiMock.playbackClose);

    closeMock.mockRejectedValueOnce(typedError);
    await store.close();
    expect(store.snapshot).not.toBeNull();
    expect(reportError).toHaveBeenCalledWith(typedError);

    closeMock.mockResolvedValueOnce();
    await store.close();
    expect(store.snapshot).toBeNull();
  });

  test("control folds the returned snapshot and reports failures", async () => {
    const paused = snapshot({ status: "paused", autoplay: false });
    const apiMock = api({
      playbackControl: vi.fn().mockResolvedValueOnce(paused).mockRejectedValueOnce(typedError),
    });
    const reportError = vi.fn();
    const store = new PlaybackStore({ api: apiMock, reportError });
    store.snapshot = snapshot();

    await expect(store.control({ type: "pause" })).resolves.toEqual(paused);
    expect(apiMock.playbackControl).toHaveBeenCalledWith({ type: "pause" });
    expect(store.snapshot).toEqual(paused);

    await expect(store.control({ type: "play" })).resolves.toBeNull();
    expect(reportError).toHaveBeenCalledWith(typedError);
    expect(store.snapshot).toEqual(paused);
  });

  test("report folds non-null responses and keeps the snapshot for null", async () => {
    const reported = snapshot({ status: "playing", positionMs: 9_000 });
    const apiMock = api({
      playbackReport: vi
        .fn()
        .mockResolvedValueOnce(reported)
        .mockResolvedValueOnce(null)
        .mockRejectedValueOnce(typedError),
    });
    const reportError = vi.fn();
    const store = new PlaybackStore({ api: apiMock, reportError });
    const initial = snapshot();
    store.snapshot = initial;
    const payload = {
      infoHash: HASH,
      fileIndex: 0,
      seekGeneration: 1,
      status: "playing",
      positionMs: 9_000,
      durationMs: 60_000,
      tracks: [],
      error: null,
    };

    await expect(store.report(payload)).resolves.toEqual(reported);
    expect(apiMock.playbackReport).toHaveBeenCalledWith(payload);
    expect(store.snapshot).toEqual(reported);

    await expect(store.report(payload)).resolves.toBeNull();
    expect(store.snapshot).toEqual(reported);

    await expect(store.report(payload)).resolves.toBeNull();
    expect(reportError).toHaveBeenCalledWith(typedError);
    expect(store.snapshot).toEqual(reported);
  });

  test("external returns the handoff without closing the active session", async () => {
    const handoff: ExternalHandoffDto = {
      infoHash: HASH,
      fileIndex: 0,
      title: "Episode 1.mp4",
      targetKind: "loopback_url",
    };
    const apiMock = api({
      playbackExternal: vi.fn().mockResolvedValueOnce(handoff).mockRejectedValueOnce(typedError),
    });
    const reportError = vi.fn();
    const store = new PlaybackStore({ api: apiMock, reportError });
    const active = snapshot();
    store.snapshot = active;

    await expect(store.external(HASH, 0, "stream")).resolves.toEqual(handoff);
    expect(apiMock.playbackExternal).toHaveBeenCalledWith(HASH, 0, "stream");
    expect(store.snapshot).toEqual(active);

    await expect(store.external(HASH, 0, "local_file")).resolves.toBeNull();
    expect(reportError).toHaveBeenCalledWith(typedError);
    expect(store.snapshot).toEqual(active);
  });

  test("surface forwards rectangles and hides without raising error toasts", async () => {
    const rect = { left: 12.5, top: 40, width: 640, height: 360 };
    const apiMock = api({
      playbackSurface: vi.fn().mockResolvedValueOnce(undefined).mockRejectedValueOnce(typedError),
    });
    const reportError = vi.fn();
    const store = new PlaybackStore({ api: apiMock, reportError });

    await store.surface(rect);
    expect(apiMock.playbackSurface).toHaveBeenCalledWith(rect);

    await store.surface(null);
    expect(apiMock.playbackSurface).toHaveBeenLastCalledWith(null);
    expect(reportError).not.toHaveBeenCalled();
  });
});
