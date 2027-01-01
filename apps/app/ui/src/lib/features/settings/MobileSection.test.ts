import "@testing-library/jest-dom/vitest";

import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/svelte";
import { afterEach, describe, expect, test, vi } from "vitest";

import { formatBytes } from "#lib/format.ts";
import { t } from "#lib/i18n/index.svelte.ts";
import type {
  AppError,
  MobilePermissionDto,
  MobileSettingsDto_Deserialize,
  MobileSettingsDto_Serialize,
  MobileStatusDto_Serialize,
  SettingsDto,
} from "#lib/ipc/index.ts";
import { SettingsStore } from "#lib/state/settings.svelte.ts";

import MobileSection from "./MobileSection.svelte";

function mobileSettings(
  overrides: Partial<MobileSettingsDto_Serialize> = {},
): MobileSettingsDto_Serialize {
  return { wifiOnly: false, batteryAware: false, ...overrides };
}

function settingsFixture(mobile: MobileSettingsDto_Serialize): SettingsDto {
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
    desktop: { startOnLogin: false, hideToTrayOnClose: false },
    update: { enabled: false, channel: "stable" },
    mobile,
  };
}

function statusFixture(
  overrides: Partial<MobileStatusDto_Serialize> = {},
): MobileStatusDto_Serialize {
  return {
    supported: true,
    blockers: [],
    network: { connected: true, metered: false, transport: "wifi" },
    battery: { percent: 80, charging: false, saver: false, deviceIdle: false },
    storage: {
      availableBytes: 1024 * 1024 * 1024,
      low: false,
      thresholdBytes: 256 * 1024 * 1024,
    },
    permissions: { notifications: "granted", localNetwork: "granted" },
    foreground: {
      running: false,
      paused: false,
      lastAction: "none",
      timedOut: false,
      lastStartError: "",
    },
    ...overrides,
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

afterEach(() => {
  cleanup();
});

describe("MobileSection", () => {
  test("shows an explicit platform note instead of controls outside Android", () => {
    const getMobileStatus = vi.fn<() => Promise<MobileStatusDto_Serialize>>();
    const store = new SettingsStore({
      api: { getMobileStatus },
      applyAppearance: vi.fn(),
      reportError: vi.fn(),
    });
    store.settings = settingsFixture(mobileSettings());
    render(MobileSection, { props: { store, platform: "desktop" } });

    expect(screen.queryAllByRole("switch")).toHaveLength(0);
    expect(screen.getByTestId("settings-section-mobile")).toHaveAttribute(
      "data-platform",
      "desktop",
    );
    expect(screen.getByTestId("settings-mobile-desktop-note")).toHaveTextContent(
      t("settings.mobile.androidNote"),
    );
    expect(getMobileStatus).not.toHaveBeenCalled();
  });

  test("saves mobile switches optimistically and reverts on failure", async () => {
    const pending = deferred<SettingsDto>();
    const setMobileSettings = vi.fn<
      (mobile: MobileSettingsDto_Deserialize) => Promise<SettingsDto>
    >(() => pending.promise);
    const store = new SettingsStore({
      api: {
        setMobileSettings,
        getMobileStatus: vi.fn(async () => statusFixture()),
      },
      applyAppearance: vi.fn(),
      reportError: vi.fn(),
    });
    store.settings = settingsFixture(mobileSettings({ batteryAware: true }));
    render(MobileSection, { props: { store, platform: "android" } });

    const wifiOnly = screen.getByRole("switch", { name: t("settings.mobile.wifiOnly") });
    const batteryAware = screen.getByRole("switch", { name: t("settings.mobile.batteryAware") });
    expect(wifiOnly).toHaveAttribute("aria-checked", "false");
    expect(batteryAware).toHaveAttribute("aria-checked", "true");

    await fireEvent.click(wifiOnly);

    expect(setMobileSettings).toHaveBeenCalledWith({ wifiOnly: true, batteryAware: true });
    expect(wifiOnly).toHaveAttribute("aria-checked", "true");
    expect(wifiOnly).toBeDisabled();
    expect(batteryAware).toBeDisabled();
    expect(screen.getByTestId("settings-status-mobile")).toHaveTextContent(t("settings.saving"));

    pending.resolve(settingsFixture(mobileSettings({ wifiOnly: true, batteryAware: true })));

    await waitFor(() => {
      expect(screen.getByTestId("settings-status-mobile")).toHaveTextContent(t("settings.saved"));
    });
    expect(wifiOnly).toHaveAttribute("aria-checked", "true");
    expect(wifiOnly).not.toBeDisabled();
    expect(store.settings?.mobile).toEqual({ wifiOnly: true, batteryAware: true });

    const failure: AppError = {
      code: "mobile_unavailable",
      message_key: "error.mobile.unavailable",
      details: { rule: "controller" },
    };
    setMobileSettings.mockRejectedValueOnce(failure);
    await fireEvent.click(wifiOnly);

    await waitFor(() => {
      expect(screen.getByTestId("settings-error-mobile")).toHaveTextContent(
        t("error.mobile.unavailable"),
      );
    });
    expect(wifiOnly).toHaveAttribute("aria-checked", "true");
    expect(wifiOnly).not.toBeDisabled();
    expect(screen.getByTestId("settings-status-mobile")).toHaveTextContent("");
    expect(store.settings?.mobile).toEqual({ wifiOnly: true, batteryAware: true });
  });

  test("loads Android status, renders device facts, and refreshes on demand", async () => {
    const first = deferred<MobileStatusDto_Serialize>();
    const second = statusFixture({
      blockers: ["wifi_only", "low_storage", "device_idle"],
      network: { connected: true, metered: true, transport: "cellular" },
      battery: { percent: 15, charging: false, saver: true, deviceIdle: true },
      storage: {
        availableBytes: 64 * 1024 * 1024,
        low: true,
        thresholdBytes: 256 * 1024 * 1024,
      },
      foreground: {
        running: true,
        paused: true,
        lastAction: "pause",
        timedOut: true,
        lastStartError: "start_failed",
      },
      permissions: { notifications: "prompt-with-rationale", localNetwork: "granted" },
    });
    const getMobileStatus = vi
      .fn<() => Promise<MobileStatusDto_Serialize>>()
      .mockReturnValueOnce(first.promise)
      .mockResolvedValueOnce(second);
    const store = new SettingsStore({
      api: { getMobileStatus },
      applyAppearance: vi.fn(),
      reportError: vi.fn(),
    });
    store.settings = settingsFixture(mobileSettings());
    render(MobileSection, { props: { store, platform: "android" } });

    expect(screen.getByTestId("mobile-status-loading")).toBeInTheDocument();
    first.resolve(statusFixture());

    await waitFor(() => {
      expect(screen.getByTestId("mobile-network")).toHaveTextContent(
        t("settings.mobile.transport.wifi"),
      );
    });
    expect(screen.getByTestId("mobile-battery")).toHaveTextContent("80%");
    expect(screen.getByTestId("mobile-storage")).toHaveTextContent(formatBytes(1024 * 1024 * 1024));
    expect(screen.getByTestId("mobile-blockers")).toHaveTextContent(t("common.none"));
    expect(screen.getByTestId("mobile-foreground")).toHaveTextContent(
      t("settings.mobile.foreground.action.none"),
    );
    expect(screen.queryByTestId("mobile-foreground-timeout")).not.toBeInTheDocument();
    expect(screen.queryByTestId("mobile-foreground-start-error")).not.toBeInTheDocument();
    expect(screen.queryByRole("button", { name: /Allow/ })).not.toBeInTheDocument();

    await fireEvent.click(screen.getByRole("button", { name: t("settings.mobile.refresh") }));

    await waitFor(() => {
      expect(screen.getByTestId("mobile-network")).toHaveTextContent(
        t("settings.mobile.transport.cellular"),
      );
    });
    expect(screen.getByTestId("mobile-network")).toHaveTextContent(
      t("settings.mobile.network.metered"),
    );
    expect(screen.getByTestId("mobile-battery")).toHaveTextContent("15%");
    expect(screen.getByTestId("mobile-battery")).toHaveTextContent(
      t("settings.mobile.battery.saver"),
    );
    expect(screen.getByTestId("mobile-battery")).toHaveTextContent(
      t("settings.mobile.battery.idle"),
    );
    expect(screen.getByTestId("mobile-storage")).toHaveTextContent(
      t("settings.mobile.storage.low"),
    );
    expect(screen.getByTestId("mobile-blockers")).toHaveTextContent(
      t("settings.mobile.blocker.wifi_only"),
    );
    expect(screen.getByTestId("mobile-blockers")).toHaveTextContent(
      t("settings.mobile.blocker.low_storage"),
    );
    expect(screen.getByTestId("mobile-blockers")).toHaveTextContent(
      t("settings.mobile.blocker.device_idle"),
    );
    expect(screen.getByTestId("mobile-foreground")).toHaveTextContent(
      t("settings.mobile.foreground.running"),
    );
    expect(screen.getByTestId("mobile-foreground")).toHaveTextContent(
      t("settings.mobile.foreground.action.pause"),
    );
    expect(screen.getByTestId("mobile-foreground-timeout")).toHaveTextContent(
      t("settings.mobile.foreground.timedOut"),
    );
    expect(screen.getByTestId("mobile-foreground-start-error")).toHaveTextContent("start_failed");
    expect(screen.getByTestId("mobile-permission-notifications")).toHaveTextContent(
      t("settings.mobile.permission.state.prompt-with-rationale"),
    );
    expect(screen.getByTestId("mobile-permission-local_network")).toHaveTextContent(
      t("settings.mobile.permission.state.granted"),
    );
    expect(
      screen.getByRole("button", {
        name: t("settings.mobile.permission.request.notifications"),
      }),
    ).toBeInTheDocument();
    expect(
      screen.queryByRole("button", {
        name: t("settings.mobile.permission.request.local_network"),
      }),
    ).not.toBeInTheDocument();
  });

  test("shows unknown storage as an active low-storage guard", async () => {
    const store = new SettingsStore({
      api: {
        getMobileStatus: vi.fn(async () =>
          statusFixture({
            blockers: ["low_storage"],
            storage: {
              availableBytes: null,
              low: true,
              thresholdBytes: 256 * 1024 * 1024,
            },
          }),
        ),
      },
      applyAppearance: vi.fn(),
      reportError: vi.fn(),
    });
    store.settings = settingsFixture(mobileSettings());
    render(MobileSection, { props: { store, platform: "android" } });

    await waitFor(() => {
      expect(screen.getByTestId("mobile-storage")).toHaveTextContent(
        t("settings.mobile.storage.unknown", {
          threshold: formatBytes(256 * 1024 * 1024),
        }),
      );
    });
    expect(screen.getByTestId("mobile-storage")).toHaveTextContent(
      t("settings.mobile.storage.low"),
    );
    expect(screen.getByTestId("mobile-blockers")).toHaveTextContent(
      t("settings.mobile.blocker.low_storage"),
    );
  });

  test("shows an inline error when status cannot be loaded", async () => {
    const failure: AppError = {
      code: "mobile_unavailable",
      message_key: "error.mobile.unavailable",
      details: { rule: "controller" },
    };
    const store = new SettingsStore({
      api: { getMobileStatus: vi.fn(() => Promise.reject(failure)) },
      applyAppearance: vi.fn(),
      reportError: vi.fn(),
    });
    store.settings = settingsFixture(mobileSettings());
    render(MobileSection, { props: { store, platform: "android" } });

    await waitFor(() => {
      expect(screen.getByTestId("mobile-status-error")).toHaveTextContent(
        t("error.mobile.unavailable"),
      );
    });
    expect(screen.queryByTestId("mobile-status-loading")).not.toBeInTheDocument();
  });

  test("requests a runtime permission and keeps failures inline", async () => {
    const pending = deferred<MobileStatusDto_Serialize>();
    const requestMobilePermission = vi
      .fn<(permission: MobilePermissionDto) => Promise<MobileStatusDto_Serialize>>()
      .mockReturnValueOnce(pending.promise)
      .mockRejectedValueOnce({
        code: "mobile_permission_failed",
        message_key: "error.mobile.permission_failed",
        details: { rule: "busy" },
      });
    const store = new SettingsStore({
      api: {
        getMobileStatus: vi.fn(async () =>
          statusFixture({
            permissions: { notifications: "prompt", localNetwork: "prompt" },
          }),
        ),
        requestMobilePermission,
      },
      applyAppearance: vi.fn(),
      reportError: vi.fn(),
    });
    store.settings = settingsFixture(mobileSettings());
    render(MobileSection, { props: { store, platform: "android" } });

    const allowNotifications = await screen.findByRole("button", {
      name: t("settings.mobile.permission.request.notifications"),
    });
    const allowLocalNetwork = screen.getByRole("button", {
      name: t("settings.mobile.permission.request.local_network"),
    });

    await fireEvent.click(allowNotifications);

    expect(requestMobilePermission).toHaveBeenCalledWith("notifications");
    expect(allowNotifications).toBeDisabled();
    expect(allowLocalNetwork).toBeDisabled();

    pending.resolve(
      statusFixture({
        permissions: { notifications: "granted", localNetwork: "prompt" },
      }),
    );

    await waitFor(() => {
      expect(screen.getByTestId("mobile-permission-notifications")).toHaveTextContent(
        t("settings.mobile.permission.state.granted"),
      );
    });
    expect(
      screen.queryByRole("button", {
        name: t("settings.mobile.permission.request.notifications"),
      }),
    ).not.toBeInTheDocument();
    expect(allowLocalNetwork).not.toBeDisabled();

    await fireEvent.click(allowLocalNetwork);

    await waitFor(() => {
      expect(screen.getByTestId("mobile-permission-error")).toHaveTextContent(
        t("error.mobile.permission_busy"),
      );
    });
    expect(screen.getByTestId("mobile-permission-error")).not.toHaveTextContent(
      t("error.rule.busy"),
    );
    expect(allowLocalNetwork).not.toBeDisabled();
  });

  test("polls Android status while mounted", async () => {
    vi.useFakeTimers();
    try {
      const getMobileStatus = vi
        .fn<() => Promise<MobileStatusDto_Serialize>>()
        .mockResolvedValueOnce(statusFixture())
        .mockResolvedValueOnce(statusFixture({ blockers: ["battery"] }));
      const store = new SettingsStore({
        api: { getMobileStatus },
        applyAppearance: vi.fn(),
        reportError: vi.fn(),
      });
      store.settings = settingsFixture(mobileSettings());
      render(MobileSection, { props: { store, platform: "android" } });

      await vi.advanceTimersByTimeAsync(0);

      expect(getMobileStatus).toHaveBeenCalledTimes(1);
      expect(screen.getByTestId("mobile-blockers")).toHaveTextContent(t("common.none"));

      await vi.advanceTimersByTimeAsync(5_000);

      expect(getMobileStatus).toHaveBeenCalledTimes(2);
      expect(screen.getByTestId("mobile-blockers")).toHaveTextContent(
        t("settings.mobile.blocker.battery"),
      );

      cleanup();
    } finally {
      cleanup();
      vi.useRealTimers();
    }
  });
});
