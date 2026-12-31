import { afterEach, describe, expect, test, vi } from "vitest";

import {
  MAX_SAFE_AREA_INSET,
  applySafeAreaInsets,
  normalizeSafeAreaInsets,
  safeAreaVariables,
  watchSafeAreaInsets,
  type SafeAreaInsetsInput,
} from "./safeArea";

function flush(): Promise<void> {
  return new Promise((resolve) => setTimeout(resolve, 0));
}

function readVar(element: HTMLElement, edge: string): string {
  return element.style.getPropertyValue(`--swarm-native-inset-${edge}`);
}

interface Deferred<T> {
  readonly promise: Promise<T>;
  resolve(value: T): void;
  reject(reason: unknown): void;
}

function deferred<T>(): Deferred<T> {
  let resolve!: (value: T) => void;
  let reject!: (reason: unknown) => void;
  const promise = new Promise<T>((res, rej) => {
    resolve = res;
    reject = rej;
  });
  return { promise, resolve, reject };
}

afterEach(() => {
  document.documentElement.removeAttribute("style");
});

describe("safe-area inset helpers", () => {
  test("normalizes missing, negative, non-finite, and oversized edges", () => {
    expect(normalizeSafeAreaInsets(undefined)).toEqual({ top: 0, right: 0, bottom: 0, left: 0 });
    expect(normalizeSafeAreaInsets(null)).toEqual({ top: 0, right: 0, bottom: 0, left: 0 });
    expect(
      normalizeSafeAreaInsets({
        top: 24,
        right: -4,
        bottom: Number.NaN,
        left: MAX_SAFE_AREA_INSET + 50,
      }),
    ).toEqual({ top: 24, right: 0, bottom: 0, left: MAX_SAFE_AREA_INSET });
    expect(
      normalizeSafeAreaInsets({ top: null, left: 12.345, right: Number.POSITIVE_INFINITY }),
    ).toEqual({
      top: 0,
      right: 0,
      bottom: 0,
      left: 12.35,
    });
    expect(normalizeSafeAreaInsets({ top: 0.5 })).toEqual({
      top: 0.5,
      right: 0,
      bottom: 0,
      left: 0,
    });
  });

  test("builds pixel-valued custom properties from a bridge payload", () => {
    expect(safeAreaVariables({ top: 28, right: 0, bottom: 16, left: 6.5 })).toEqual({
      "--swarm-native-inset-top": "28px",
      "--swarm-native-inset-right": "0px",
      "--swarm-native-inset-bottom": "16px",
      "--swarm-native-inset-left": "6.5px",
    });
  });

  test("writes the custom properties on the document root and ignores a missing target", () => {
    applySafeAreaInsets(document.documentElement, { top: 24, right: 1, bottom: 48, left: 2 });
    expect(readVar(document.documentElement, "top")).toBe("24px");
    expect(readVar(document.documentElement, "right")).toBe("1px");
    expect(readVar(document.documentElement, "bottom")).toBe("48px");
    expect(readVar(document.documentElement, "left")).toBe("2px");

    applySafeAreaInsets(document.documentElement, { top: -10 });
    expect(readVar(document.documentElement, "top")).toBe("0px");
    expect(readVar(document.documentElement, "bottom")).toBe("0px");

    expect(() => applySafeAreaInsets(null, { top: 10 })).not.toThrow();
  });
});

describe("watchSafeAreaInsets", () => {
  test("applies the first reading and refreshes on resize, rotation, and visibility changes", async () => {
    const read = vi.fn<() => Promise<SafeAreaInsetsInput>>(() =>
      Promise.resolve({ top: 24, right: 0, bottom: 16, left: 0 }),
    );
    const stop = watchSafeAreaInsets(document.documentElement, window, read);
    expect(read).toHaveBeenCalledTimes(1);
    await vi.waitFor(() => expect(readVar(document.documentElement, "top")).toBe("24px"));
    expect(readVar(document.documentElement, "bottom")).toBe("16px");

    read.mockResolvedValue({ top: 0, right: 32, bottom: 16, left: 0 });
    window.dispatchEvent(new Event("resize"));
    await vi.waitFor(() => expect(readVar(document.documentElement, "right")).toBe("32px"));
    expect(readVar(document.documentElement, "top")).toBe("0px");

    read.mockResolvedValue({ top: 28, right: 0, bottom: 20, left: 0 });
    window.dispatchEvent(new Event("orientationchange"));
    await vi.waitFor(() => expect(readVar(document.documentElement, "top")).toBe("28px"));

    read.mockResolvedValue({ top: 28, right: 0, bottom: 44, left: 0 });
    document.dispatchEvent(new Event("visibilitychange"));
    await vi.waitFor(() => expect(readVar(document.documentElement, "bottom")).toBe("44px"));

    stop();
    expect(read).toHaveBeenCalledTimes(4);
    window.dispatchEvent(new Event("resize"));
    document.dispatchEvent(new Event("visibilitychange"));
    expect(read).toHaveBeenCalledTimes(4);
  });

  test("coalesces overlapping refreshes and ignores late responses after cleanup", async () => {
    const first = deferred<SafeAreaInsetsInput>();
    const second = deferred<SafeAreaInsetsInput>();
    const read = vi
      .fn<() => Promise<SafeAreaInsetsInput>>()
      .mockReturnValueOnce(first.promise)
      .mockReturnValueOnce(second.promise);

    const stop = watchSafeAreaInsets(document.documentElement, window, read);
    window.dispatchEvent(new Event("resize"));
    window.dispatchEvent(new Event("orientationchange"));
    document.dispatchEvent(new Event("visibilitychange"));
    expect(read).toHaveBeenCalledTimes(1);
    expect(readVar(document.documentElement, "top")).toBe("");

    first.resolve({ top: 24, right: 0, bottom: 0, left: 0 });
    await flush();
    expect(readVar(document.documentElement, "top")).toBe("24px");
    expect(read).toHaveBeenCalledTimes(2);
    expect(readVar(document.documentElement, "bottom")).toBe("0px");

    // Three more events while the follow-up is in flight coalesce into one
    // queued refresh, but cleanup before it resolves discards the response.
    window.dispatchEvent(new Event("resize"));
    window.dispatchEvent(new Event("orientationchange"));
    document.dispatchEvent(new Event("visibilitychange"));
    expect(read).toHaveBeenCalledTimes(2);
    stop();
    second.resolve({ top: 99, right: 0, bottom: 0, left: 0 });
    await flush();
    expect(readVar(document.documentElement, "top")).toBe("24px");
    expect(read).toHaveBeenCalledTimes(2);

    window.dispatchEvent(new Event("resize"));
    document.dispatchEvent(new Event("visibilitychange"));
    await flush();
    expect(read).toHaveBeenCalledTimes(2);
  });

  test("keeps the last applied insets when a refresh fails and tolerates a null window", async () => {
    const read = vi
      .fn<() => Promise<SafeAreaInsetsInput>>()
      .mockResolvedValueOnce({ top: 24, right: 0, bottom: 0, left: 0 })
      .mockRejectedValueOnce(new Error("platform unavailable"));
    const stop = watchSafeAreaInsets(document.documentElement, window, read);
    await flush();
    expect(readVar(document.documentElement, "top")).toBe("24px");

    window.dispatchEvent(new Event("resize"));
    await flush();
    expect(read).toHaveBeenCalledTimes(2);
    expect(readVar(document.documentElement, "top")).toBe("24px");
    stop();

    const neverRead = vi.fn<() => Promise<SafeAreaInsetsInput>>();
    const noop = watchSafeAreaInsets(document.documentElement, null, neverRead);
    expect(neverRead).not.toHaveBeenCalled();
    expect(() => noop()).not.toThrow();
  });
});
