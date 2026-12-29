import { afterEach, beforeEach, describe, expect, test, vi } from "vitest";

const { setUiSettingsMock } = vi.hoisted(() => ({
  setUiSettingsMock: vi.fn(),
}));

vi.mock("#lib/ipc/index.ts", () => ({
  setUiSettings: setUiSettingsMock,
  toAppError: (error: unknown) => error,
}));

import type { DesignAppearance } from "@swarm/ui";

import type { UiSettingsDto } from "#lib/ipc/index.ts";
import { appearance } from "./appearance.svelte.ts";
import {
  DEFAULT_UI_APPEARANCE,
  applyPersistedAppearance,
  currentUiSettings,
  reconcileAppearance,
} from "./uiAppearance.ts";

const DARK: DesignAppearance = { theme: "dark", density: "compact", direction: "rtl" };
const DARK_UI: UiSettingsDto = { ...DARK };

beforeEach(() => {
  appearance.hydrate(DEFAULT_UI_APPEARANCE);
  setUiSettingsMock.mockReset();
  setUiSettingsMock.mockImplementation((ui: UiSettingsDto) => Promise.resolve({ ui }));
});

afterEach(() => {
  appearance.hydrate(DEFAULT_UI_APPEARANCE);
});

describe("appearance reconciliation with persisted UI settings", () => {
  test("migrates a stored local preference when the core still holds defaults", () => {
    const stored = { theme: "dark", density: "compact", direction: "rtl" } as const;
    expect(reconcileAppearance(stored, DEFAULT_UI_APPEARANCE)).toEqual({
      apply: stored,
      persist: true,
    });
  });

  test("the persisted core value wins once it differs from defaults", () => {
    const stored = { theme: "light", density: "compact", direction: "ltr" } as const;
    expect(reconcileAppearance(stored, DARK_UI)).toEqual({
      apply: DARK_UI,
      persist: false,
    });
    const other = { theme: "amoled", density: "comfortable", direction: "ltr" } as const;
    expect(reconcileAppearance(other, DARK_UI)).toEqual({
      apply: DARK_UI,
      persist: false,
    });
  });

  test("no write happens when both sides agree on defaults", () => {
    expect(reconcileAppearance(DEFAULT_UI_APPEARANCE, DEFAULT_UI_APPEARANCE)).toEqual({
      apply: DEFAULT_UI_APPEARANCE,
      persist: false,
    });
  });

  test("applies the core value without writing back", () => {
    applyPersistedAppearance(DARK_UI);
    expect(appearance.current).toEqual(DARK);
    expect(currentUiSettings()).toEqual(DARK_UI);
    expect(setUiSettingsMock).not.toHaveBeenCalled();
  });

  test("persists a migrated local choice to the core", () => {
    appearance.hydrate(DARK);
    setUiSettingsMock.mockClear();
    appearance.hydrate(DEFAULT_UI_APPEARANCE);
    // Simulate a stored local preference that is not yet reflected in the core.
    appearance.setTheme("dark");
    applyPersistedAppearance(DEFAULT_UI_APPEARANCE);
    expect(appearance.current.theme).toBe("dark");
    expect(setUiSettingsMock).toHaveBeenCalledTimes(1);
    expect(setUiSettingsMock).toHaveBeenCalledWith(currentUiSettings());
  });

  test("reset/hydrate keep the exported wire shape complete", () => {
    appearance.hydrate({ theme: "amoled", density: "compact", direction: "rtl" });
    expect(currentUiSettings()).toEqual({
      theme: "amoled",
      density: "compact",
      direction: "rtl",
    });
  });
});
