import { COLOR_ROLES, THEME_COLORS, type ColorRole } from "@swarm/ui";
import { afterEach, describe, expect, test, vi } from "vitest";

import {
  AMOLED_BLACK_ROLES,
  applyDynamicColor,
  dynamicColorVariables,
  normalizeDynamicColor,
  normalizeDynamicColorScheme,
  watchDynamicColor,
  type DynamicColorReader,
  type DynamicColorSelection,
} from "./dynamicColor";

function flush(): Promise<void> {
  return new Promise((resolve) => setTimeout(resolve, 0));
}

function scheme(prefix: string): Record<ColorRole, string> {
  return Object.fromEntries(COLOR_ROLES.map((role) => [role, `#${prefix}1122`])) as Record<
    ColorRole,
    string
  >;
}

function selection(): DynamicColorSelection {
  return {
    light: {
      ...scheme("aa"),
      primary: "#aabbcc",
      surface: "#f0f0f0",
    },
    dark: {
      ...scheme("bb"),
      primary: "#112233",
      surface: "#101010",
    },
  };
}

function payload(): Record<string, unknown> {
  return { available: true, light: selection().light, dark: selection().dark };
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

describe("dynamic color normalization", () => {
  test("accepts a complete scheme and lowercases hex values", () => {
    const normalized = normalizeDynamicColorScheme({
      ...scheme("aa"),
      primary: "#AABBCC",
    });
    expect(normalized).not.toBeNull();
    expect(normalized?.primary).toBe("#aabbcc");
    expect(Object.keys(normalized ?? {}).sort()).toEqual([...COLOR_ROLES].sort());
  });

  test("rejects missing roles and malformed hex values", () => {
    expect(normalizeDynamicColorScheme(null)).toBeNull();
    expect(normalizeDynamicColorScheme([])).toBeNull();
    expect(normalizeDynamicColorScheme("nope")).toBeNull();

    const missing: Record<string, unknown> = { ...scheme("aa") };
    delete missing.surfaceTint;
    expect(normalizeDynamicColorScheme(missing)).toBeNull();

    for (const bad of ["", "#12345", "#1234567", "#gggggg", "aabbcc", "rgb(0, 0, 0)", 42]) {
      expect(normalizeDynamicColorScheme({ ...scheme("aa"), primary: bad })).toBeNull();
    }
  });

  test("requires available true and both valid schemes", () => {
    expect(normalizeDynamicColor(undefined)).toBeNull();
    expect(
      normalizeDynamicColor({ available: false, light: selection().light, dark: selection().dark }),
    ).toBeNull();
    expect(
      normalizeDynamicColor({ available: true, light: selection().light, dark: null }),
    ).toBeNull();
    expect(
      normalizeDynamicColor({
        available: true,
        light: selection().light,
        dark: { ...selection().dark, outline: "bad" },
      }),
    ).toBeNull();

    const normalized = normalizeDynamicColor(payload());
    expect(normalized).toEqual(selection());
  });
});

describe("dynamic color variables", () => {
  test("maps every role to its CSS custom property for light and dark themes", () => {
    const current = selection();
    const light = dynamicColorVariables(current, "light");
    const dark = dynamicColorVariables(current, "dark");
    expect(light).not.toBeNull();
    expect(dark).not.toBeNull();
    expect(Object.keys(light ?? {})).toHaveLength(COLOR_ROLES.length);
    for (const role of COLOR_ROLES) {
      const kebab = role.replace(/[A-Z]/g, (letter) => `-${letter.toLowerCase()}`);
      expect(light?.[`--md-sys-color-${kebab}`]).toBe(current.light[role]);
      expect(dark?.[`--md-sys-color-${kebab}`]).toBe(current.dark[role]);
    }
    expect(light?.["--md-sys-color-primary"]).toBe("#aabbcc");
    expect(light?.["--md-sys-color-on-primary-container"]).toBe("#aa1122");
    expect(dark?.["--md-sys-color-primary"]).toBe("#112233");
  });

  test("amoled keeps dark accents and forces the surface family to black", () => {
    const current = selection();
    const amoled = dynamicColorVariables(current, "amoled");
    expect(amoled).not.toBeNull();
    for (const role of AMOLED_BLACK_ROLES) {
      const kebab = role.replace(/[A-Z]/g, (letter) => `-${letter.toLowerCase()}`);
      expect(amoled?.[`--md-sys-color-${kebab}`]).toBe("#000000");
      expect(THEME_COLORS.amoled[role]).toBe("#000000");
    }
    expect(amoled?.["--md-sys-color-primary"]).toBe("#112233");
    expect(amoled?.["--md-sys-color-on-surface"]).toBe("#bb1122");
    expect(dynamicColorVariables(null, "light")).toBeNull();
  });
});

describe("applyDynamicColor", () => {
  test("writes and clears the owned custom properties on the root element", () => {
    const root = document.documentElement;
    applyDynamicColor(root, selection(), "light");
    expect(root.style.getPropertyValue("--md-sys-color-primary")).toBe("#aabbcc");
    expect(root.style.getPropertyValue("--md-sys-color-on-primary-container")).toBe("#aa1122");
    expect(root.style.getPropertyValue("--md-sys-color-surface-container-highest")).toBe("#aa1122");

    applyDynamicColor(root, selection(), "dark");
    expect(root.style.getPropertyValue("--md-sys-color-primary")).toBe("#112233");
    expect(root.style.getPropertyValue("--md-sys-color-surface")).toBe("#101010");

    applyDynamicColor(root, selection(), "amoled");
    expect(root.style.getPropertyValue("--md-sys-color-primary")).toBe("#112233");
    expect(root.style.getPropertyValue("--md-sys-color-surface")).toBe("#000000");
    expect(root.style.getPropertyValue("--md-sys-color-surface-container-highest")).toBe("#000000");

    applyDynamicColor(root, null, "dark");
    for (const role of COLOR_ROLES) {
      const kebab = role.replace(/[A-Z]/g, (letter) => `-${letter.toLowerCase()}`);
      expect(root.style.getPropertyValue(`--md-sys-color-${kebab}`)).toBe("");
    }
    expect(() => applyDynamicColor(null, selection(), "light")).not.toThrow();
  });
});

describe("watchDynamicColor", () => {
  test("reads on mount and refreshes on visibility changes", async () => {
    const read = vi
      .fn<DynamicColorReader>()
      .mockResolvedValueOnce(payload())
      .mockResolvedValueOnce({ available: false, light: null, dark: null });
    const updates: Array<DynamicColorSelection | null> = [];
    const stop = watchDynamicColor(window, read, (value) => updates.push(value));
    expect(read).toHaveBeenCalledTimes(1);
    await vi.waitFor(() => expect(updates).toHaveLength(1));
    expect(updates[0]).toEqual(selection());

    document.dispatchEvent(new Event("visibilitychange"));
    await vi.waitFor(() => expect(updates).toHaveLength(2));
    expect(updates[1]).toBeNull();
    expect(read).toHaveBeenCalledTimes(2);

    stop();
    document.dispatchEvent(new Event("visibilitychange"));
    expect(read).toHaveBeenCalledTimes(2);
  });

  test("keeps the last palette on failure and ignores late responses after cleanup", async () => {
    const read = vi
      .fn<DynamicColorReader>()
      .mockResolvedValueOnce(payload())
      .mockRejectedValueOnce(new Error("platform unavailable"));
    const updates: Array<DynamicColorSelection | null> = [];
    const stop = watchDynamicColor(window, read, (value) => updates.push(value));
    await vi.waitFor(() => expect(updates).toHaveLength(1));
    document.dispatchEvent(new Event("visibilitychange"));
    await vi.waitFor(() => expect(read).toHaveBeenCalledTimes(2));
    await flush();
    expect(updates).toHaveLength(1);

    const late = deferred<unknown>();
    read.mockImplementationOnce(() => late.promise);
    document.dispatchEvent(new Event("visibilitychange"));
    expect(read).toHaveBeenCalledTimes(3);
    stop();
    late.resolve(payload());
    await flush();
    expect(updates).toHaveLength(1);
  });

  test("coalesces overlapping refreshes into one follow-up read", async () => {
    const pending: Array<Deferred<unknown>> = [];
    const read = vi.fn<DynamicColorReader>(() => {
      const next = deferred<unknown>();
      pending.push(next);
      return next.promise;
    });
    const updates: Array<DynamicColorSelection | null> = [];
    const stop = watchDynamicColor(window, read, (value) => updates.push(value));
    expect(read).toHaveBeenCalledTimes(1);

    document.dispatchEvent(new Event("visibilitychange"));
    document.dispatchEvent(new Event("visibilitychange"));
    expect(read).toHaveBeenCalledTimes(1);

    pending[0]?.resolve({ available: false, light: null, dark: null });
    await flush();
    expect(updates).toEqual([null]);
    await vi.waitFor(() => expect(read).toHaveBeenCalledTimes(2));
    pending[1]?.resolve(payload());
    await vi.waitFor(() => expect(updates).toHaveLength(2));
    expect(updates[1]).toEqual(selection());
    expect(read).toHaveBeenCalledTimes(2);
    stop();
  });

  test("returns a no-op cleanup without a window", () => {
    const neverRead = vi.fn<DynamicColorReader>();
    const noop = watchDynamicColor(null, neverRead, () => {});
    expect(neverRead).not.toHaveBeenCalled();
    expect(() => noop()).not.toThrow();
  });
});
