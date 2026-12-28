import { describe, expect, test, vi } from "vitest";

import type { AppError, SampleProjection, SampleRun } from "#lib/ipc/index.ts";

import { SampleStore, type SampleRunner, type SampleStoreOptions } from "./sample.svelte.ts";

function runOf(label: string, counter: number): SampleRun {
  const projection: SampleProjection = { status: "current", label, counter, lastSeq: 2 };
  return {
    response: { label, counter, snapshotSeq: 1, deltaSeq: 2 },
    events: 2,
    attempts: 1,
    projection,
    rejection: null,
  };
}

function invalidRequest(): AppError {
  return {
    code: "invalid_request",
    message_key: "error.ipc.invalid_request",
    details: { field: "increment", rule: "out_of_range" },
  };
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

function storeWith(options: SampleStoreOptions): {
  store: SampleStore;
  reportError: ReturnType<typeof vi.fn>;
  dismissError: ReturnType<typeof vi.fn>;
} {
  const reportError = vi.fn();
  const dismissError = vi.fn();
  const store = new SampleStore({ reportError, dismissError, ...options });
  return { store, reportError, dismissError };
}

describe("sample projection store", () => {
  test("publishes a running flag and commits the projection on success", async () => {
    const pending = deferred<SampleRun>();
    const runner = vi.fn(() => pending.promise);
    const { store, reportError, dismissError } = storeWith({ runner });

    const result = store.run({ label: "swarm", increment: 7 });
    expect(store.running).toBe(true);
    expect(store.projection.status).toBe("idle");
    expect(store.lastRun).toBeNull();

    const run = runOf("swarm", 7);
    pending.resolve(run);

    await expect(result).resolves.toBe(run);
    expect(runner).toHaveBeenCalledWith({ label: "swarm", increment: 7 });
    expect(store.running).toBe(false);
    expect(store.lastRun).toEqual(run);
    expect(store.projection).toEqual({
      status: "current",
      label: "swarm",
      counter: 7,
      lastSeq: 2,
    });
    expect(store.error).toBeNull();
    expect(store.errorMessage).toBeNull();
    expect(reportError).not.toHaveBeenCalled();
    expect(dismissError).not.toHaveBeenCalled();
  });

  test("keeps typed error state, marks the projection stale, and reports the error", async () => {
    const success = runOf("swarm", 7);
    const runner = vi
      .fn<SampleRunner>()
      .mockResolvedValueOnce(success)
      .mockRejectedValueOnce(invalidRequest());
    const { store, reportError } = storeWith({ runner });

    await store.run({ label: "swarm", increment: 7 });
    const failed = await store.run({ label: "swarm", increment: 0 });

    expect(failed).toBeNull();
    expect(store.running).toBe(false);
    expect(store.lastRun).toBeNull();
    expect(store.projection).toEqual({
      status: "stale",
      label: "swarm",
      counter: 7,
      lastSeq: 2,
    });
    expect(store.error).toEqual(invalidRequest());
    expect(store.errorMessage).toBe("The request was not valid.");
    expect(reportError).toHaveBeenCalledWith(invalidRequest());
  });

  test("normalizes non-envelope failures before reporting them", async () => {
    const runner = vi.fn<SampleRunner>().mockRejectedValue("boom");
    const { store, reportError } = storeWith({ runner });

    const result = await store.run({ label: "swarm", increment: 1 });

    expect(result).toBeNull();
    const expected: AppError = {
      code: "ipc_unavailable",
      message_key: "error.ipc.unavailable",
      details: {},
    };
    expect(store.error).toEqual(expected);
    expect(store.errorMessage).toBe("The app shell is not reachable. Restart Swarm and try again.");
    expect(store.projection.status).toBe("stale");
    expect(reportError).toHaveBeenCalledWith(expected);
  });

  test("dismisses the previous error toast after a later success", async () => {
    const runner = vi
      .fn<SampleRunner>()
      .mockRejectedValueOnce(invalidRequest())
      .mockResolvedValueOnce(runOf("swarm", 3));
    const { store, dismissError } = storeWith({ runner });

    await store.run({ label: "", increment: 0 });
    expect(store.error).not.toBeNull();

    await store.run({ label: "swarm", increment: 3 });

    expect(store.error).toBeNull();
    expect(dismissError).toHaveBeenCalledExactlyOnceWith("invalid_request");
  });

  test("ignores a second run while one is already in flight", async () => {
    const pending = deferred<SampleRun>();
    const runner = vi.fn(() => pending.promise);
    const { store } = storeWith({ runner });

    const first = store.run({ label: "swarm", increment: 7 });
    const second = await store.run({ label: "other", increment: 1 });

    expect(second).toBeNull();
    expect(runner).toHaveBeenCalledTimes(1);
    expect(store.running).toBe(true);

    pending.resolve(runOf("swarm", 7));
    await expect(first).resolves.toMatchObject({ projection: { counter: 7 } });
    expect(store.running).toBe(false);
  });
});
