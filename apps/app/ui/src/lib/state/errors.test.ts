import { describe, expect, test } from "vitest";

import type { AppError } from "#lib/ipc/index.ts";

import { ErrorToastStore } from "./errors.svelte.ts";

function envelope(code: string, messageKey = "error.ipc.internal"): AppError {
  return { code, message_key: messageKey, details: {} };
}

describe("error toast store", () => {
  test("normalizes untrusted failures and localizes their message", () => {
    const store = new ErrorToastStore();

    const toast = store.push(new Error("transport dropped"));

    expect(toast).toMatchObject({
      code: "ipc_unavailable",
      messageKey: "error.ipc.unavailable",
      message: "The app shell is not reachable. Restart Swarm and try again.",
      count: 1,
    });
    expect(store.items).toHaveLength(1);
    expect(store.latest).toEqual(toast);
  });

  test("merges repeated failures with the same code and moves them to the end", () => {
    const store = new ErrorToastStore();
    const invalid = envelope("invalid_request", "error.ipc.invalid_request");
    const unavailable = envelope("ipc_unavailable", "error.ipc.unavailable");

    const first = store.pushAppError(invalid);
    const second = store.pushAppError(unavailable);
    const third = store.pushAppError(invalid);

    expect(store.items.map((item) => item.code)).toEqual(["ipc_unavailable", "invalid_request"]);
    expect(third.id).toBe(first.id);
    expect(third.count).toBe(2);
    expect(second.count).toBe(1);
    expect(store.latest?.code).toBe("invalid_request");
    expect(store.latest?.count).toBe(2);
  });

  test("keys entries by error code even when the message key is shared", () => {
    const store = new ErrorToastStore();

    store.pushAppError(envelope("invalid_request", "error.ipc.invalid_request"));
    store.pushAppError(envelope("invalid_argument", "error.ipc.invalid_request"));

    expect(store.items).toHaveLength(2);
    expect(store.items.map((item) => item.code)).toEqual(["invalid_request", "invalid_argument"]);
  });

  test("refreshes the displayed message when a repeated code carries a new key", () => {
    const store = new ErrorToastStore();

    store.pushAppError(envelope("invalid_request", "error.ipc.invalid_request"));
    const updated = store.pushAppError(envelope("invalid_request", "error.ipc.internal"));

    expect(store.items).toHaveLength(1);
    expect(updated.count).toBe(2);
    expect(updated.messageKey).toBe("error.ipc.internal");
    expect(updated.message).toBe("Something went wrong inside the app.");
  });

  test("falls back to the internal message for unknown message keys", () => {
    const store = new ErrorToastStore();

    const toast = store.pushAppError(envelope("future_code", "error.future.unknown"));

    expect(toast.code).toBe("future_code");
    expect(toast.messageKey).toBe("error.future.unknown");
    expect(toast.message).toBe("Something went wrong inside the app.");
  });

  test("dismisses one code without disturbing the others and clears on demand", () => {
    const store = new ErrorToastStore();
    store.pushAppError(envelope("first_code"));
    store.pushAppError(envelope("second_code"));

    store.dismiss("first_code");
    expect(store.items.map((item) => item.code)).toEqual(["second_code"]);
    store.dismiss("missing_code");
    expect(store.items.map((item) => item.code)).toEqual(["second_code"]);

    store.clear();
    expect(store.items).toEqual([]);
    expect(store.latest).toBeUndefined();
  });
});
