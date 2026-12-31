import { afterEach, describe, expect, test, vi } from "vitest";

import {
  IPC_PROTOCOL_VERSION,
  type AppError,
  type CoreSubscription,
  type GlobalStatsDto,
  type TorrentDto_Serialize,
} from "#lib/ipc/index.ts";

import { TorrentsStore, type TorrentsStoreOptions } from "./torrents.svelte.ts";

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

function stats(): GlobalStatsDto {
  return {
    downloadBps: 0,
    uploadBps: 0,
    downloadedBytes: 0,
    uploadedBytes: 0,
    torrentCount: 0,
    downloading: 0,
    seeding: 0,
    paused: 0,
    queued: 0,
    history: [],
  };
}

function envelope(seq: number, payload: unknown): unknown {
  return {
    protocolVersion: IPC_PROTOCOL_VERSION,
    seq,
    emittedAtMs: 1_798_425_600_000,
    payload,
  };
}

function snapshot(seq: number, rows: TorrentDto_Serialize[]): unknown {
  return envelope(seq, { type: "snapshot", snapshot: { torrents: rows } });
}

function delta(seq: number, upserted: TorrentDto_Serialize[], removed: string[] = []): unknown {
  return envelope(seq, { type: "delta", delta: { upserted, removed } });
}

function deferred<T>(): {
  promise: Promise<T>;
  resolve: (value: T) => void;
  reject: (reason: unknown) => void;
} {
  let resolve!: (value: T) => void;
  let reject!: (reason: unknown) => void;
  const promise = new Promise<T>((res, rej) => {
    resolve = res;
    reject = rej;
  });
  return { promise, resolve, reject };
}

class FakeSubscription {
  closed = false;
  readonly #handler: (envelope: unknown) => void;

  constructor(handler: (envelope: unknown) => void) {
    this.#handler = handler;
  }

  emit(envelope: unknown): void {
    if (!this.closed) {
      this.#handler(envelope);
    }
  }

  subscription(): CoreSubscription {
    return {
      snapshot: { torrents: [] },
      close: () => {
        this.closed = true;
      },
    };
  }
}

function harness() {
  const subscriptions: FakeSubscription[] = [];
  const subscribeCore = vi.fn(
    (onEnvelope: (envelope: unknown) => void): Promise<CoreSubscription> => {
      const entry = new FakeSubscription(onEnvelope);
      subscriptions.push(entry);
      return Promise.resolve(entry.subscription());
    },
  );
  const setCoreViewport = vi.fn<(hashes: readonly string[]) => Promise<void>>(() =>
    Promise.resolve(),
  );
  const reportError = vi.fn<(error: AppError) => void>();
  const options = (overrides: Partial<TorrentsStoreOptions> = {}): TorrentsStoreOptions => ({
    api: {
      subscribeCore,
      setCoreViewport,
      listLabels: vi.fn(() => Promise.resolve([])),
      getGlobalStats: vi.fn(() => Promise.resolve(stats())),
    },
    reportError,
    viewportThrottleMs: 250,
    reconnectDelayMs: 25,
    ...overrides,
  });
  return { subscriptions, subscribeCore, setCoreViewport, reportError, options };
}

async function startedStore(
  harnessed: ReturnType<typeof harness>,
): Promise<{ store: TorrentsStore; subscription: FakeSubscription }> {
  const store = new TorrentsStore(harnessed.options());
  await store.start();
  const subscription = harnessed.subscriptions[0];
  if (subscription === undefined) {
    throw new Error("expected subscription");
  }
  return { store, subscription };
}

afterEach(() => {
  vi.useRealTimers();
});

describe("torrents store viewport reporting", () => {
  test("queues viewport reports until the first snapshot arrives", async () => {
    vi.useFakeTimers();
    const harnessed = harness();
    const store = new TorrentsStore(harnessed.options());
    const first = row({ infoHash: "1".repeat(40) }).infoHash;
    store.setViewport([first]);
    expect(harnessed.setCoreViewport).not.toHaveBeenCalled();

    await store.start();
    expect(store.projection.status).toBe("idle");
    expect(harnessed.setCoreViewport).not.toHaveBeenCalled();
  });

  test("sends the queued viewport immediately once the stream is current", async () => {
    vi.useFakeTimers();
    const { subscriptions, setCoreViewport, options } = harness();
    const store = new TorrentsStore(options());
    const hash = "1".repeat(40);
    store.setViewport([hash]);
    await store.start();
    const subscription = subscriptions[0];
    if (subscription === undefined) {
      throw new Error("expected subscription");
    }
    subscription.emit(snapshot(1, [row({ infoHash: hash })]));
    expect(store.projection.status).toBe("current");
    expect(setCoreViewport).toHaveBeenCalledTimes(1);
    expect(setCoreViewport).toHaveBeenCalledWith([hash]);
  });

  test("throttles viewport updates and sends only the latest desired viewport", async () => {
    vi.useFakeTimers();
    const harnessed = harness();
    const { store, subscription } = await startedStore(harnessed);
    subscription.emit(snapshot(1, []));
    const hashA = "a".repeat(40);
    const hashB = "b".repeat(40);
    const hashC = "c".repeat(40);

    store.setViewport([hashA]);
    expect(harnessed.setCoreViewport).toHaveBeenCalledTimes(1);
    expect(harnessed.setCoreViewport).toHaveBeenLastCalledWith([hashA]);
    await Promise.resolve();

    store.setViewport([hashB]);
    store.setViewport([hashC]);
    await vi.advanceTimersByTimeAsync(249);
    expect(harnessed.setCoreViewport).toHaveBeenCalledTimes(1);
    await vi.advanceTimersByTimeAsync(1);
    expect(harnessed.setCoreViewport).toHaveBeenCalledTimes(2);
    expect(harnessed.setCoreViewport).toHaveBeenLastCalledWith([hashC]);
  });

  test("ignores identical and duplicate-only viewport reports", async () => {
    vi.useFakeTimers();
    const harnessed = harness();
    const { store, subscription } = await startedStore(harnessed);
    subscription.emit(snapshot(1, []));
    const hashA = "a".repeat(40);
    const hashB = "b".repeat(40);

    store.setViewport([hashA, hashB]);
    await Promise.resolve();
    expect(harnessed.setCoreViewport).toHaveBeenCalledTimes(1);

    store.setViewport([hashA, hashB]);
    store.setViewport([hashA, hashA, hashB]);
    await vi.advanceTimersByTimeAsync(1000);
    expect(harnessed.setCoreViewport).toHaveBeenCalledTimes(1);

    store.setViewport([hashA, hashA, hashB]);
    store.setViewport([hashB, hashA]);
    await vi.advanceTimersByTimeAsync(250);
    expect(harnessed.setCoreViewport).toHaveBeenCalledTimes(2);
    expect(harnessed.setCoreViewport).toHaveBeenLastCalledWith([hashB, hashA]);
  });

  test("resends the desired viewport immediately after a reconnect snapshot", async () => {
    vi.useFakeTimers();
    const harnessed = harness();
    const { store, subscription } = await startedStore(harnessed);
    subscription.emit(snapshot(1, []));
    const hashA = "a".repeat(40);
    const hashB = "b".repeat(40);
    store.setViewport([hashA]);
    expect(harnessed.setCoreViewport).toHaveBeenCalledTimes(1);
    await Promise.resolve();

    // A sequence gap asks for a reconnect; the old channel is closed.
    subscription.emit(delta(99, []));
    expect(store.projection.status).toBe("stale");
    expect(subscription.closed).toBe(true);

    store.setViewport([hashB]);
    expect(harnessed.setCoreViewport).toHaveBeenCalledTimes(1);

    await vi.advanceTimersByTimeAsync(25);
    const replacement = harnessed.subscriptions[1];
    if (replacement === undefined) {
      throw new Error("expected replacement subscription");
    }
    expect(harnessed.subscribeCore).toHaveBeenCalledTimes(2);
    replacement.emit(snapshot(1, []));
    expect(store.projection.status).toBe("current");
    expect(harnessed.setCoreViewport).toHaveBeenCalledTimes(2);
    expect(harnessed.setCoreViewport).toHaveBeenLastCalledWith([hashB]);
  });

  test("reports a failed viewport send and retries after the throttle window", async () => {
    vi.useFakeTimers();
    const harnessed = harness();
    const failure = new Error("viewport failed");
    harnessed.setCoreViewport.mockRejectedValueOnce(failure).mockResolvedValue(undefined);
    const { store, subscription } = await startedStore(harnessed);
    subscription.emit(snapshot(1, []));
    const hash = "a".repeat(40);

    store.setViewport([hash]);
    expect(harnessed.setCoreViewport).toHaveBeenCalledTimes(1);
    await Promise.resolve();
    await Promise.resolve();
    expect(harnessed.reportError).toHaveBeenCalledTimes(1);
    expect(harnessed.reportError.mock.calls[0]?.[0].code).toBe("ipc_unavailable");

    await vi.advanceTimersByTimeAsync(249);
    expect(harnessed.setCoreViewport).toHaveBeenCalledTimes(1);
    await vi.advanceTimersByTimeAsync(1);
    expect(harnessed.setCoreViewport).toHaveBeenCalledTimes(2);
    expect(harnessed.setCoreViewport).toHaveBeenLastCalledWith([hash]);
  });

  test("cancels pending reports and ignores in-flight completions after stop", async () => {
    vi.useFakeTimers();
    const harnessed = harness();
    const pending = deferred<void>();
    harnessed.setCoreViewport.mockReturnValueOnce(pending.promise);
    const { store, subscription } = await startedStore(harnessed);
    subscription.emit(snapshot(1, []));
    const hashA = "a".repeat(40);
    const hashB = "b".repeat(40);

    store.setViewport([hashA]);
    expect(harnessed.setCoreViewport).toHaveBeenCalledTimes(1);
    store.setViewport([hashB]);
    store.stop();
    expect(subscription.closed).toBe(true);

    pending.resolve();
    await Promise.resolve();
    await vi.advanceTimersByTimeAsync(1000);
    expect(harnessed.setCoreViewport).toHaveBeenCalledTimes(1);

    store.setViewport([hashA]);
    await vi.advanceTimersByTimeAsync(1000);
    expect(harnessed.setCoreViewport).toHaveBeenCalledTimes(1);
    expect(harnessed.reportError).not.toHaveBeenCalled();
  });
});
