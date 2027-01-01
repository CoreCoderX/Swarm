import "@testing-library/jest-dom/vitest";

import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/svelte";
import { afterEach, describe, expect, test, vi } from "vitest";

import { t } from "#lib/i18n/index.svelte.ts";
import type { AppError, DesktopSettingsDto, SettingsDto } from "#lib/ipc/index.ts";
import { SettingsStore } from "#lib/state/settings.svelte.ts";

import DesktopSection from "./DesktopSection.svelte";

function desktopSettings(overrides: Partial<DesktopSettingsDto> = {}): DesktopSettingsDto {
  return { startOnLogin: false, hideToTrayOnClose: false, ...overrides };
}

function settingsFixture(desktop: DesktopSettingsDto): SettingsDto {
  return {
    queue: { maxActiveDownloads: 3, maxActiveSeeds: 3 },
    speed: {
      normal: { downloadBps: 0, uploadBps: 0 },
      alternate: { downloadBps: 524288, uploadBps: 131072 },
      schedule: { enabled: false, days: 127, startMinute: 60, endMinute: 480 },
    },
    seeding: { ratio: null, timeMinutes: null, action: "pause" },
    completion: { notify: false, openFolder: false, runProgram: null },
    network: {
      listenPort: null,
      listenMode: "tcpAndUtp",
      enableDht: true,
      enableTrackers: true,
      enableLocalDiscovery: true,
      enableUpnp: false,
      proxyUrl: null,
      bindDeviceName: null,
      killSwitch: false,
    },
    paths: { downloadRoot: null },
    ui: { theme: "light", density: "comfortable", direction: "ltr" },
    advanced: { maxPendingIncomingHandshakeChecks: 4096 },
    watch: { enabled: false, folder: null, outputFolder: null },
    search: {
      torrentsCsvEnabled: false,
      internetArchiveEnabled: true,
      prowlarrEnabled: false,
      prowlarrUrl: null,
      torznabEnabled: false,
      torznabUrl: null,
    },
    desktop,
    update: { enabled: false, channel: "stable" },
    mobile: { wifiOnly: false, batteryAware: false },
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

function makeStore(
  persisted: DesktopSettingsDto,
  setDesktopSettings: (desktop: DesktopSettingsDto) => Promise<SettingsDto>,
): SettingsStore {
  const store = new SettingsStore({
    api: { setDesktopSettings },
    reportError: vi.fn(),
  });
  store.settings = settingsFixture(persisted);
  return store;
}

afterEach(() => {
  cleanup();
});

describe("DesktopSection", () => {
  test("saves desktop switches optimistically and disables them while pending", async () => {
    const pending = deferred<SettingsDto>();
    const setDesktopSettings = vi.fn<(desktop: DesktopSettingsDto) => Promise<SettingsDto>>(
      () => pending.promise,
    );
    const store = makeStore(desktopSettings({ hideToTrayOnClose: true }), setDesktopSettings);
    render(DesktopSection, { props: { store, platform: "desktop" } });

    const startOnLogin = screen.getByRole("switch", {
      name: t("settings.desktop.startOnLogin"),
    });
    const hideToTray = screen.getByRole("switch", {
      name: t("settings.desktop.hideToTrayOnClose"),
    });
    expect(startOnLogin).toHaveAttribute("aria-checked", "false");
    expect(hideToTray).toHaveAttribute("aria-checked", "true");

    await fireEvent.click(startOnLogin);

    expect(setDesktopSettings).toHaveBeenCalledWith({
      startOnLogin: true,
      hideToTrayOnClose: true,
    });
    expect(startOnLogin).toHaveAttribute("aria-checked", "true");
    expect(startOnLogin).toBeDisabled();
    expect(hideToTray).toBeDisabled();
    expect(screen.getByTestId("settings-status-desktop")).toHaveTextContent(t("settings.saving"));

    const updated = settingsFixture(
      desktopSettings({ startOnLogin: true, hideToTrayOnClose: true }),
    );
    pending.resolve(updated);

    await waitFor(() => {
      expect(screen.getByTestId("settings-status-desktop")).toHaveTextContent(t("settings.saved"));
    });
    expect(startOnLogin).toHaveAttribute("aria-checked", "true");
    expect(startOnLogin).not.toBeDisabled();
    expect(store.settings?.desktop).toEqual({ startOnLogin: true, hideToTrayOnClose: true });

    setDesktopSettings.mockResolvedValueOnce(
      settingsFixture(desktopSettings({ startOnLogin: true, hideToTrayOnClose: false })),
    );
    await fireEvent.click(hideToTray);
    await waitFor(() => {
      expect(setDesktopSettings).toHaveBeenLastCalledWith({
        startOnLogin: true,
        hideToTrayOnClose: false,
      });
    });
    await waitFor(() => {
      expect(hideToTray).toHaveAttribute("aria-checked", "false");
    });
  });

  test("reverts the switch and shows the rule message when the OS login item fails", async () => {
    const failure: AppError = {
      code: "desktop_autostart_failed",
      message_key: "error.desktop.autostart_failed",
      details: { rule: "os_error" },
    };
    const setDesktopSettings = vi.fn<(desktop: DesktopSettingsDto) => Promise<SettingsDto>>(() =>
      Promise.reject(failure),
    );
    const store = makeStore(desktopSettings(), setDesktopSettings);
    render(DesktopSection, { props: { store, platform: "desktop" } });

    const startOnLogin = screen.getByRole("switch", {
      name: t("settings.desktop.startOnLogin"),
    });
    await fireEvent.click(startOnLogin);

    await waitFor(() => {
      expect(screen.getByTestId("settings-error-desktop")).toHaveTextContent(
        t("error.rule.os_error"),
      );
    });
    expect(startOnLogin).toHaveAttribute("aria-checked", "false");
    expect(startOnLogin).not.toBeDisabled();
    expect(screen.getByTestId("settings-status-desktop")).toHaveTextContent("");
    expect(store.settings?.desktop).toEqual({ startOnLogin: false, hideToTrayOnClose: false });
  });

  test("treats Flatpak as desktop but disables start-on-login with a dedicated note", async () => {
    const setDesktopSettings = vi.fn<(desktop: DesktopSettingsDto) => Promise<SettingsDto>>(
      (desktop) => Promise.resolve(settingsFixture(desktop)),
    );
    const store = makeStore(desktopSettings(), setDesktopSettings);
    render(DesktopSection, { props: { store, platform: "flatpak" } });

    expect(screen.getByTestId("settings-section-desktop")).toHaveAttribute(
      "data-platform",
      "flatpak",
    );
    const startOnLogin = screen.getByRole("switch", {
      name: t("settings.desktop.startOnLogin"),
    });
    const hideToTray = screen.getByRole("switch", {
      name: t("settings.desktop.hideToTrayOnClose"),
    });
    expect(startOnLogin).toBeDisabled();
    expect(startOnLogin).toHaveAttribute("aria-checked", "false");
    expect(screen.getByTestId("settings-desktop-flatpak-note")).toHaveTextContent(
      t("settings.desktop.startOnLoginFlatpak"),
    );
    expect(hideToTray).not.toBeDisabled();

    await fireEvent.click(hideToTray);
    await waitFor(() => {
      expect(setDesktopSettings).toHaveBeenCalledWith({
        startOnLogin: false,
        hideToTrayOnClose: true,
      });
    });
    await waitFor(() => {
      expect(hideToTray).toHaveAttribute("aria-checked", "true");
    });
  });

  test("shows an explicit platform note instead of dead controls on Android", () => {
    const store = makeStore(desktopSettings(), vi.fn());
    render(DesktopSection, { props: { store, platform: "android" } });

    expect(screen.queryAllByRole("switch")).toHaveLength(0);
    expect(screen.getByTestId("settings-section-desktop")).toHaveAttribute(
      "data-platform",
      "android",
    );
    expect(screen.getByTestId("settings-desktop-android-note")).toHaveTextContent(
      t("settings.desktop.androidNote"),
    );
  });
});
