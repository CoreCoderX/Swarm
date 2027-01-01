import { afterEach, describe, expect, test, vi } from "vitest";

import {
  IPC_PROTOCOL_VERSION,
  type AppError,
  type ExternalSourceDto_Serialize,
  type ExternalSourceSubscription,
} from "#lib/ipc/index.ts";

import {
  ExternalSourcesStore,
  supportsExternalSources,
  type ExternalSourcesStoreOptions,
} from "./externalSources.svelte.ts";

const MAGNET = "magnet:?xt=urn%3Abtih%3A" + "a".repeat(40);

function magnetSource(text = MAGNET): ExternalSourceDto_Serialize {
  return { kind: "magnet", text, fileName: null, fileBytes: null };
}

function fileSource(): ExternalSourceDto_Serialize {
  return { kind: "file", text: "", fileName: "example.torrent", fileBytes: [100, 101] };
}

function envelope(seq: number, payload: unknown): unknown {
  return {
    protocolVersion: IPC_PROTOCOL_VERSION,
    seq,
    emittedAtMs: 1_798_425_600_000,
    payload,
  };
}

function snapshot(seq: number, pending: ExternalSourceDto_Serialize[]): unknown {
  return envelope(seq, { type: "snapshot", pending });
}

function source(seq: number, entry: ExternalSourceDto_Serialize): unknown {
  return envelope(seq, { type: "source", source: entry });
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

  subscription(): ExternalSourceSubscription {
    return {
      close: () => {
        this.closed = true;
      },
    };
  }
}

function harness() {
  const subscriptions: FakeSubscription[] = [];
  const subscribe = vi.fn(
    (onEnvelope: (envelope: unknown) => void): Promise<ExternalSourceSubscription> => {
      const entry = new FakeSubscription(onEnvelope);
      subscriptions.push(entry);
      return Promise.resolve(entry.subscription());
    },
  );
  const reportError = vi.fn<(error: AppError) => void>();
  const options = (overrides: Partial<ExternalSourcesStoreOptions> = {}) => ({
    subscribe,
    reportError,
    reconnectDelayMs: 25,
    ...overrides,
  });
  return { subscriptions, subscribe, reportError, options };
}

afterEach(() => {
  vi.useRealTimers();
});

describe("external-source store", () => {
  test("queues snapshot sources in order and shifts them oldest first", async () => {
    const { subscriptions, subscribe, options } = harness();
    const store = new ExternalSourcesStore(options());
    expect(store.next).toBeUndefined();
    store.shift();

    const magnet = magnetSource();
    const file = fileSource();
    await store.start();

    expect(subscribe).toHaveBeenCalledTimes(1);
    expect(subscriptions).toHaveLength(1);
    subscriptions[0]?.emit(snapshot(1, [magnet, file]));

    expect(store.projection).toEqual({ status: "current", lastSeq: 1, queue: [magnet, file] });
    expect(store.queue).toEqual([magnet, file]);
    expect(store.next).toEqual(magnet);

    store.shift();
    expect(store.queue).toEqual([file]);
    expect(store.next).toEqual(file);

    store.shift();
    expect(store.queue).toEqual([]);
    expect(store.next).toBeUndefined();
    store.shift();
    expect(store.queue).toEqual([]);
  });

  test("appends live sources and ignores a second start while running", async () => {
    const { subscriptions, subscribe, options } = harness();
    const store = new ExternalSourcesStore(options());
    const magnet = magnetSource();
    const file = fileSource();

    await store.start();
    await store.start();
    expect(subscribe).toHaveBeenCalledTimes(1);

    subscriptions[0]?.emit(snapshot(1, [magnet]));
    subscriptions[0]?.emit(source(2, file));
    expect(store.queue).toEqual([magnet, file]);
  });

  test("reconnects after a stream violation and keeps queued sources", async () => {
    vi.useFakeTimers();
    const { subscriptions, subscribe, options } = harness();
    const store = new ExternalSourcesStore(options());
    const magnet = magnetSource();
    const file = fileSource();

    await store.start();
    subscriptions[0]?.emit(snapshot(1, [magnet]));
    // Sequence gap: seq 3 arrives where seq 2 is required.
    subscriptions[0]?.emit(source(3, file));

    expect(store.projection).toEqual({ status: "stale", lastSeq: 1, queue: [magnet] });
    expect(subscriptions[0]?.closed).toBe(true);
    expect(subscribe).toHaveBeenCalledTimes(1);

    await vi.advanceTimersByTimeAsync(24);
    expect(subscribe).toHaveBeenCalledTimes(1);
    await vi.advanceTimersByTimeAsync(1);

    expect(subscribe).toHaveBeenCalledTimes(2);
    expect(store.projection).toEqual({ status: "idle", lastSeq: 0, queue: [magnet] });

    subscriptions[1]?.emit(snapshot(1, [file]));
    expect(store.projection).toEqual({ status: "current", lastSeq: 1, queue: [magnet, file] });
  });

  test("stop closes the subscription, keeps the queue, and ignores late envelopes", async () => {
    vi.useFakeTimers();
    const { subscriptions, options } = harness();
    const store = new ExternalSourcesStore(options());
    const magnet = magnetSource();

    await store.start();
    subscriptions[0]?.emit(snapshot(1, [magnet]));
    subscriptions[0]?.emit(source(3, fileSource()));

    // A reconnect is pending when the store stops.
    store.stop();
    expect(subscriptions[0]?.closed).toBe(true);
    expect(store.projection).toEqual({ status: "idle", lastSeq: 0, queue: [magnet] });

    subscriptions[0]?.emit(source(2, fileSource()));
    await vi.advanceTimersByTimeAsync(100);
    expect(store.queue).toEqual([magnet]);
  });

  test("closes a subscription that resolves after stop", async () => {
    let resolveSubscribe: ((subscription: ExternalSourceSubscription) => void) | undefined;
    const close = vi.fn();
    const subscribe = vi.fn(
      () =>
        new Promise<ExternalSourceSubscription>((resolve) => {
          resolveSubscribe = resolve;
        }),
    );
    const store = new ExternalSourcesStore({ subscribe });
    const started = store.start();

    store.stop();
    resolveSubscribe?.({ close });
    await started;

    expect(close).toHaveBeenCalledTimes(1);
    expect(store.projection).toEqual({ status: "idle", lastSeq: 0, queue: [] });
  });

  test("reports a failed subscription and reconnects on the retry delay", async () => {
    vi.useFakeTimers();
    const failure: AppError = {
      code: "invalid_request",
      message_key: "error.ipc.invalid_request",
      details: { field: "on_event", rule: "missing" },
    };
    const subscribe = vi
      .fn<(onEnvelope: (envelope: unknown) => void) => Promise<ExternalSourceSubscription>>()
      .mockRejectedValueOnce(failure)
      .mockResolvedValueOnce({ close: vi.fn() });
    const reportError = vi.fn();
    const store = new ExternalSourcesStore({ subscribe, reportError, reconnectDelayMs: 25 });

    await store.start();
    expect(reportError).toHaveBeenCalledWith(failure);
    expect(subscribe).toHaveBeenCalledTimes(1);
    expect(store.projection).toEqual({ status: "idle", lastSeq: 0, queue: [] });

    await vi.advanceTimersByTimeAsync(25);
    expect(subscribe).toHaveBeenCalledTimes(2);
    expect(reportError).toHaveBeenCalledTimes(1);
  });
});

describe("supportsExternalSources", () => {
  test("desktop, flatpak, and android shells all deliver external sources", () => {
    expect(supportsExternalSources("desktop")).toBe(true);
    expect(supportsExternalSources("flatpak")).toBe(true);
    expect(supportsExternalSources("android")).toBe(true);
  });
});
