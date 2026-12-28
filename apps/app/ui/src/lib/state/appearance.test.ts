import { DEFAULT_APPEARANCE } from "@swarm/ui";
import { describe, expect, test } from "vitest";

import {
  APPEARANCE_STORAGE_KEY,
  AppearanceStore,
  parseStoredAppearance,
  type AppearanceStorage,
} from "./appearance.svelte.ts";

function memoryStorage(initial?: string): AppearanceStorage & { value: string | null } {
  return {
    value: initial ?? null,
    getItem(key: string) {
      return key === APPEARANCE_STORAGE_KEY ? this.value : null;
    },
    setItem(key: string, value: string) {
      if (key === APPEARANCE_STORAGE_KEY) {
        this.value = value;
      }
    },
  };
}

describe("appearance persistence", () => {
  test("parses valid stored JSON", () => {
    expect(
      parseStoredAppearance(
        JSON.stringify({ theme: "amoled", density: "compact", direction: "rtl" }),
      ),
    ).toEqual({ theme: "amoled", density: "compact", direction: "rtl" });
  });

  test("falls back per axis for missing or invalid values", () => {
    expect(parseStoredAppearance(null)).toEqual(DEFAULT_APPEARANCE);
    expect(parseStoredAppearance("not json")).toEqual(DEFAULT_APPEARANCE);
    expect(parseStoredAppearance("null")).toEqual(DEFAULT_APPEARANCE);
    expect(parseStoredAppearance('"dark"')).toEqual(DEFAULT_APPEARANCE);
    expect(
      parseStoredAppearance(JSON.stringify({ theme: "dark", density: "huge", direction: 4 })),
    ).toEqual({
      theme: "dark",
      density: DEFAULT_APPEARANCE.density,
      direction: DEFAULT_APPEARANCE.direction,
    });
  });

  test("loads persisted preferences on construction", () => {
    const storage = memoryStorage(
      JSON.stringify({ theme: "dark", density: "compact", direction: "rtl" }),
    );
    const store = new AppearanceStore(storage);

    expect(store.current).toEqual({ theme: "dark", density: "compact", direction: "rtl" });
  });

  test("updates one axis at a time and persists the full appearance", () => {
    const storage = memoryStorage();
    const store = new AppearanceStore(storage);

    store.setTheme("dark");
    store.setDensity("compact");
    store.setDirection("rtl");

    expect(store.current).toEqual({ theme: "dark", density: "compact", direction: "rtl" });
    expect(JSON.parse(storage.value ?? "null")).toEqual({
      theme: "dark",
      density: "compact",
      direction: "rtl",
    });
  });

  test("ignores values outside the design-system options", () => {
    const storage = memoryStorage();
    const store = new AppearanceStore(storage);

    store.setTheme("neon");
    store.setDensity("tiny");
    store.setDirection("ttb");

    expect(store.current).toEqual(DEFAULT_APPEARANCE);
  });

  test("resets to defaults and persists them", () => {
    const storage = memoryStorage(
      JSON.stringify({ theme: "amoled", density: "compact", direction: "rtl" }),
    );
    const store = new AppearanceStore(storage);

    store.reset();

    expect(store.current).toEqual(DEFAULT_APPEARANCE);
    expect(JSON.parse(storage.value ?? "null")).toEqual(DEFAULT_APPEARANCE);
  });

  test("survives storage that throws", () => {
    const throwing: AppearanceStorage = {
      getItem() {
        throw new Error("blocked");
      },
      setItem() {
        throw new Error("blocked");
      },
    };
    const store = new AppearanceStore(throwing);

    expect(store.current).toEqual(DEFAULT_APPEARANCE);
    expect(() => {
      store.setTheme("dark");
    }).not.toThrow();
    expect(store.current.theme).toBe("dark");
  });

  test("works without storage", () => {
    const store = new AppearanceStore(null);
    store.setDirection("rtl");
    expect(store.current.direction).toBe("rtl");
  });
});
