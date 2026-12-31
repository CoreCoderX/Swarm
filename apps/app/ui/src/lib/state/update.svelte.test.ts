import { afterEach, describe, expect, test, vi } from "vitest";

import {
  IPC_PROTOCOL_VERSION,
  type AppError,
  type UpdateStatusDto_Serialize,
  type UpdateSubscription,
} from "#lib/ipc/index.ts";

import { UpdateStore, type UpdateStoreOptions } from "./update.svelte.ts";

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

function envelope(seq: number, payload: unknown): unknown {
  return {
    protocolVersion: IPC_PROTOCOL_VERSION,
    seq,
    emittedAtMs: 1_798_425_600_000,
    payload,
  };
}

function snapshot(seq: number, value: UpdateStatusDto_Serialize): unknown {
  return envelope(seq, { type: "snapshot", status: value });
}

function statusEvent(seq: number, value: UpdateStatusDto_Serialize): unknown {
  return envelope(seq, { type: "status", status: value });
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

  subscription(): UpdateSubscription {
    return {
      snapshot: status(),
      close: () => {
        this.closed = true;
      },
    };
  }
}

function harness() {
  const subscriptions: FakeSubscription[] = [];
  const subscribe = vi.fn(
    (onEnvelope: (envelope: unknown) => void): Promise<UpdateSubscription> => {
      const entry = new FakeSubscription(onEnvelope);
      subscriptions.push(entry);
      return Promise.resolve(entry.subscription());
    },
  );
  const checkForUpdate = vi.fn<() => Promise<UpdateStatusDto_Serialize>>(() =>
    Promise.resolve(status({ phase: "checking" })),
  );
  const downloadAndInstallUpdate = vi.fn<() => Promise<UpdateStatusDto_Serialize>>(() =>
    Promise.resolve(status({ phase: "downloading", downloadedBytes: 0, totalBytes: 100 })),
  );
  const cancelUpdate = vi.fn<() => Promise<UpdateStatusDto_Serialize>>(() =>
    Promise.resolve(status()),
  );
  const reportError = vi.fn<(error: AppError) => void>();
  const options = (overrides: Partial<UpdateStoreOptions> = {}) => ({
    api: {
      subscribeUpdate: subscribe,
      checkForUpdate,
      downloadAndInstallUpdate,
      cancelUpdate,
    },
    reportError,
    reconnectDelayMs: 25,
    ...overrides,
  });
  return {
    subscriptions,
    subscribe,
    checkForUpdate,
    downloadAndInstallUpdate,
    cancelUpdate,
    reportError,
    options,
  };
}

afterEach(() => {
  vi.useRealTimers();
});

describe("update store", () => {
  test("projects snapshot and contiguous status events", async () => {
    const { subscriptions, subscribe, options } = harness();
    const store = new UpdateStore(options());
    expect(store.update).toBeNull();
    expect(store.status).toBe("idle");

    await store.start();
    expect(subscribe).toHaveBeenCalledTimes(1);
    expect(subscriptions).toHaveLength(1);

    const initial = status();
    subscriptions[0]?.emit(snapshot(1, initial));
    expect(store.status).toBe("current");
    expect(store.update).toEqual(initial);
    expect(store.projection).toEqual({ status: "current", lastSeq: 1, update: initial });

    const available = status({ phase: "available", availableVersion: "2.0.0" });
    subscriptions[0]?.emit(statusEvent(2, available));
    expect(store.update).toEqual(available);
    expect(store.projection.lastSeq).toBe(2);
  });

  test("ignores a second start and keeps the last status across stop", async () => {
    const { subscriptions, subscribe, options } = harness();
    const store = new UpdateStore(options());
    const initial = status({ phase: "up_to_date" });

    await store.start();
    await store.start();
    expect(subscribe).toHaveBeenCalledTimes(1);
    subscriptions[0]?.emit(snapshot(1, initial));

    store.stop();
    expect(subscriptions[0]?.closed).toBe(true);
    expect(store.projection).toEqual({ status: "idle", lastSeq: 0, update: initial });
  });

  test("reconnects after a stream violation and keeps the last status", async () => {
    vi.useFakeTimers();
    const { subscriptions, subscribe, options } = harness();
    const store = new UpdateStore(options());
    const initial = status({ phase: "available", availableVersion: "2.0.0" });

    await store.start();
    subscriptions[0]?.emit(snapshot(1, initial));
    // Sequence gap: seq 3 arrives where seq 2 is required.
    subscriptions[0]?.emit(statusEvent(3, status({ phase: "ready" })));

    expect(store.projection).toEqual({ status: "stale", lastSeq: 1, update: initial });
    expect(subscriptions[0]?.closed).toBe(true);
    expect(subscribe).toHaveBeenCalledTimes(1);

    await vi.advanceTimersByTimeAsync(24);
    expect(subscribe).toHaveBeenCalledTimes(1);
    await vi.advanceTimersByTimeAsync(1);

    expect(subscribe).toHaveBeenCalledTimes(2);
    expect(store.projection).toEqual({ status: "idle", lastSeq: 0, update: initial });

    const recovered = status({ phase: "idle" });
    subscriptions[1]?.emit(snapshot(1, recovered));
    expect(store.projection).toEqual({ status: "current", lastSeq: 1, update: recovered });
  });

  test("closes a subscription that resolves after stop", async () => {
    let resolveSubscribe: ((subscription: UpdateSubscription) => void) | undefined;
    const close = vi.fn();
    const subscribe = vi.fn(
      () =>
        new Promise<UpdateSubscription>((resolve) => {
          resolveSubscribe = resolve;
        }),
    );
    const store = new UpdateStore({ api: { subscribeUpdate: subscribe } });
    const started = store.start();

    store.stop();
    resolveSubscribe?.({ snapshot: status(), close });
    await started;

    expect(close).toHaveBeenCalledTimes(1);
    expect(store.projection).toEqual({ status: "idle", lastSeq: 0, update: null });
  });

  test("reports a failed subscription and reconnects on the retry delay", async () => {
    vi.useFakeTimers();
    const failure: AppError = {
      code: "invalid_request",
      message_key: "error.ipc.invalid_request",
      details: { field: "on_event", rule: "missing" },
    };
    const subscribe = vi
      .fn<(onEnvelope: (envelope: unknown) => void) => Promise<UpdateSubscription>>()
      .mockRejectedValueOnce(failure)
      .mockResolvedValueOnce({ snapshot: status(), close: vi.fn() });
    const reportError = vi.fn();
    const store = new UpdateStore({
      api: { subscribeUpdate: subscribe },
      reportError,
      reconnectDelayMs: 25,
    });

    await store.start();
    expect(reportError).toHaveBeenCalledWith(failure);
    expect(subscribe).toHaveBeenCalledTimes(1);
    expect(store.projection).toEqual({ status: "idle", lastSeq: 0, update: null });

    await vi.advanceTimersByTimeAsync(25);
    expect(subscribe).toHaveBeenCalledTimes(2);
    expect(reportError).toHaveBeenCalledTimes(1);
  });

  test("forwards update actions and folds responses without advancing the sequence", async () => {
    const { subscriptions, checkForUpdate, downloadAndInstallUpdate, cancelUpdate, options } =
      harness();
    const store = new UpdateStore(options());
    await store.start();
    subscriptions[0]?.emit(snapshot(1, status()));

    const checking = status({ phase: "checking" });
    checkForUpdate.mockResolvedValueOnce(checking);
    await expect(store.check()).resolves.toEqual({ ok: true, status: checking });
    expect(checkForUpdate).toHaveBeenCalledTimes(1);
    expect(store.update).toEqual(checking);
    expect(store.projection.lastSeq).toBe(1);

    const downloading = status({ phase: "downloading", downloadedBytes: 0, totalBytes: 100 });
    downloadAndInstallUpdate.mockResolvedValueOnce(downloading);
    await expect(store.downloadAndInstall()).resolves.toEqual({ ok: true, status: downloading });
    expect(store.update).toEqual(downloading);
    expect(store.projection.lastSeq).toBe(1);

    const idle = status();
    cancelUpdate.mockResolvedValueOnce(idle);
    await expect(store.cancel()).resolves.toEqual({ ok: true, status: idle });
    expect(store.update).toEqual(idle);
  });

  test("returns normalized command failures inline without replacing the status", async () => {
    const { subscriptions, checkForUpdate, options } = harness();
    const store = new UpdateStore(options());
    await store.start();
    const initial = status({ phase: "available", availableVersion: "2.0.0" });
    subscriptions[0]?.emit(snapshot(1, initial));

    const failure: AppError = {
      code: "update_busy",
      message_key: "error.update.busy",
      details: { rule: "busy" },
    };
    checkForUpdate.mockRejectedValueOnce(failure);
    await expect(store.check()).resolves.toEqual({ ok: false, error: failure });
    expect(store.update).toEqual(initial);

    checkForUpdate.mockRejectedValueOnce(new Error("transport down"));
    await expect(store.check()).resolves.toEqual({
      ok: false,
      error: { code: "ipc_unavailable", message_key: "error.ipc.unavailable", details: {} },
    });
    expect(store.update).toEqual(initial);
  });
});
