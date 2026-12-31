import { describe, expect, test, vi } from "vitest";

import type {
  AppError,
  ConnectionInfoDto_Serialize,
  DesktopSettingsDto,
  LabelDto,
  MobilePermissionDto,
  MobileSettingsDto_Deserialize,
  MobileStatusDto_Serialize,
  QueueLimitsDto,
  SearchProviderInfoDto_Serialize,
  SettingsDto,
  UiSettingsDto,
} from "#lib/ipc/index.ts";
import { SettingsStore } from "#lib/state/settings.svelte.ts";

function settingsFixture(ui?: UiSettingsDto): SettingsDto {
  return {
    queue: { maxActiveDownloads: 3, maxActiveSeeds: 3 },
    speed: {
      normal: { downloadBps: 0, uploadBps: 0 },
      alternate: { downloadBps: 524288, uploadBps: 131072 },
      schedule: { enabled: false, days: 127, startMinute: 60, endMinute: 480 },
    },
    seeding: { ratio: null, timeMinutes: null, action: "pause" },
    completion: { notify: true, openFolder: false, runProgram: null },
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
    ui: ui ?? { theme: "light", density: "comfortable", direction: "ltr" },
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
    mobile: { wifiOnly: false, batteryAware: false },
  };
}

function mobileStatusFixture(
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
    permissions: { notifications: "granted", localNetwork: "prompt" },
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

function invalidRequest(field: string, rule: string): AppError {
  return {
    code: "invalid_request",
    message_key: "error.ipc.invalid_request",
    details: { field, rule },
  };
}

interface Deferred<T> {
  readonly promise: Promise<T>;
  resolve(value: T): void;
}

function deferred<T>(): Deferred<T> {
  let resolve: (value: T) => void = () => undefined;
  const promise = new Promise<T>((res) => {
    resolve = res;
  });
  return {
    promise,
    resolve: (value) => {
      resolve(value);
    },
  };
}

describe("SettingsStore", () => {
  test("loads settings and labels, then applies persisted appearance", async () => {
    const base = settingsFixture({ theme: "dark", density: "compact", direction: "rtl" });
    const labels: LabelDto[] = [{ name: "archive", count: 2 }];
    const applyAppearance = vi.fn();
    const store = new SettingsStore({
      api: {
        getSettings: () => Promise.resolve(base),
        listLabels: () => Promise.resolve(labels),
      },
      applyAppearance,
      reportError: vi.fn(),
    });

    await store.load();

    expect(store.settings).toEqual(base);
    expect(store.labels).toEqual(labels);
    expect(store.loadError).toBeNull();
    expect(store.loading).toBe(false);
    expect(applyAppearance).toHaveBeenCalledExactlyOnceWith(base.ui);
  });

  test("keeps typed load errors and reports them", async () => {
    const failure = invalidRequest("name", "empty");
    const reportError = vi.fn();
    const store = new SettingsStore({
      api: {
        getSettings: () => Promise.reject(failure),
        listLabels: () => Promise.resolve([]),
      },
      applyAppearance: vi.fn(),
      reportError,
    });

    await store.load();

    expect(store.settings).toBeNull();
    expect(store.labels).toEqual([]);
    expect(store.loadError).toEqual(failure);
    expect(store.loading).toBe(false);
    expect(reportError).toHaveBeenCalledWith(failure);
  });

  test("normalizes non-envelope load failures and ignores overlapping loads", async () => {
    const pending = deferred<SettingsDto>();
    const getSettings = vi.fn(() => pending.promise);
    const reportError = vi.fn();
    const store = new SettingsStore({
      api: {
        getSettings,
        listLabels: () => Promise.resolve([]),
      },
      applyAppearance: vi.fn(),
      reportError,
    });

    const first = store.load();
    const second = store.load();
    expect(getSettings).toHaveBeenCalledTimes(1);
    pending.resolve(settingsFixture());
    await Promise.all([first, second]);
    expect(store.settings).not.toBeNull();

    const failing = new SettingsStore({
      api: {
        getSettings: () => Promise.reject(new Error("transport")),
        listLabels: () => Promise.resolve([]),
      },
      applyAppearance: vi.fn(),
      reportError,
    });
    await failing.load();

    expect(failing.loadError).toEqual({
      code: "ipc_unavailable",
      message_key: "error.ipc.unavailable",
      details: {},
    });
    expect(reportError).toHaveBeenCalledWith(failing.loadError);
  });

  test("saves queue limits and commits the returned settings", async () => {
    const base = settingsFixture();
    const limits: QueueLimitsDto = { maxActiveDownloads: 5, maxActiveSeeds: 4 };
    const updated: SettingsDto = { ...base, queue: limits };
    let received: QueueLimitsDto | null = null;
    const store = new SettingsStore({
      api: {
        setQueueSettings: (value) => {
          received = value;
          return Promise.resolve(updated);
        },
      },
      applyAppearance: vi.fn(),
      reportError: vi.fn(),
    });

    const outcome = await store.saveQueue(limits);

    expect(received).toEqual(limits);
    expect(outcome).toEqual({ ok: true, settings: updated });
    expect(store.settings).toEqual(updated);
  });

  test("returns and reports typed save failures without changing settings", async () => {
    const failure = invalidRequest("max_active_downloads", "zero");
    const reportError = vi.fn();
    const store = new SettingsStore({
      api: {
        setQueueSettings: () => Promise.reject(failure),
      },
      applyAppearance: vi.fn(),
      reportError,
    });

    const outcome = await store.saveQueue({ maxActiveDownloads: 0, maxActiveSeeds: 2 });

    expect(outcome).toEqual({ ok: false, error: failure });
    expect(store.settings).toBeNull();
    expect(reportError).toHaveBeenCalledExactlyOnceWith(failure);
  });

  test("keeps the newest settings when appearance saves resolve out of order", async () => {
    const first = deferred<SettingsDto>();
    const second = deferred<SettingsDto>();
    const calls: Deferred<SettingsDto>[] = [first, second];
    let index = 0;
    const store = new SettingsStore({
      api: {
        setUiSettings: () => {
          const next = calls[index];
          index += 1;
          return next === undefined ? Promise.reject(new Error("unexpected call")) : next.promise;
        },
      },
      applyAppearance: vi.fn(),
      reportError: vi.fn(),
    });

    const dark: UiSettingsDto = { theme: "dark", density: "comfortable", direction: "ltr" };
    const amoled: UiSettingsDto = { theme: "amoled", density: "comfortable", direction: "ltr" };
    const firstOutcome = store.saveUi(dark);
    const secondOutcome = store.saveUi(amoled);

    const amoledSettings = settingsFixture(amoled);
    const darkSettings = settingsFixture(dark);
    second.resolve(amoledSettings);
    await expect(secondOutcome).resolves.toEqual({ ok: true, settings: amoledSettings });
    first.resolve(darkSettings);
    await expect(firstOutcome).resolves.toEqual({ ok: true, settings: darkSettings });

    expect(store.settings).toEqual(amoledSettings);
  });

  test("deletes a label and refreshes the label list", async () => {
    let current: LabelDto[] = [
      { name: "archive", count: 2 },
      { name: "linux", count: 1 },
    ];
    const deleted: string[] = [];
    const store = new SettingsStore({
      api: {
        deleteLabel: (name) => {
          deleted.push(name);
          current = current.filter((label) => label.name !== name);
          return Promise.resolve(true);
        },
        listLabels: () => Promise.resolve(current),
      },
      applyAppearance: vi.fn(),
      reportError: vi.fn(),
    });

    const outcome = await store.removeLabel("archive");

    expect(outcome).toEqual({ ok: true });
    expect(deleted).toEqual(["archive"]);
    expect(store.labels).toEqual([{ name: "linux", count: 1 }]);
  });

  test("reports label deletion failures and keeps the existing labels", async () => {
    const failure = invalidRequest("name", "empty");
    const reportError = vi.fn();
    const store = new SettingsStore({
      api: {
        deleteLabel: () => Promise.reject(failure),
      },
      applyAppearance: vi.fn(),
      reportError,
    });

    const outcome = await store.removeLabel("archive");

    expect(outcome).toEqual({ ok: false, error: failure });
    expect(store.labels).toEqual([]);
    expect(reportError).toHaveBeenCalledWith(failure);
  });

  test("saves search settings without keys and commits returned settings", async () => {
    const base = settingsFixture();
    const search = {
      torrentsCsvEnabled: true,
      internetArchiveEnabled: true,
      prowlarrEnabled: true,
      prowlarrUrl: "http://127.0.0.1:9696",
      torznabEnabled: false,
      torznabUrl: null,
    };
    const updated: SettingsDto = { ...base, search };
    let received: unknown = null;
    const store = new SettingsStore({
      api: {
        setSearchSettings: (value) => {
          received = value;
          return Promise.resolve(updated);
        },
      },
      applyAppearance: vi.fn(),
      reportError: vi.fn(),
    });

    const outcome = await store.saveSearch(search);

    expect(received).toEqual(search);
    expect(outcome).toEqual({ ok: true, settings: updated });
    expect(JSON.stringify(outcome)).not.toContain("apiKey");
  });

  test("loads search providers and surfaces typed failures", async () => {
    const providers: SearchProviderInfoDto_Serialize[] = [
      {
        provider: "prowlarr",
        enabled: true,
        ready: false,
        reason: "api_key_missing",
        keyConfigured: false,
        capabilities: {
          defaultEnabled: false,
          configurableUrl: true,
          supportsConnectionTest: true,
          apiKey: "required",
          fetchesTorrentBytes: true,
        },
      },
    ];
    const okStore = new SettingsStore({
      api: { getSearchProviders: () => Promise.resolve(providers) },
      applyAppearance: vi.fn(),
      reportError: vi.fn(),
    });
    await expect(okStore.loadSearchProviders()).resolves.toEqual({ ok: true, providers });

    const failingStore = new SettingsStore({
      api: { getSearchProviders: () => Promise.reject(new Error("transport")) },
      applyAppearance: vi.fn(),
      reportError: vi.fn(),
    });
    const failed = await failingStore.loadSearchProviders();
    expect(failed).toEqual({
      ok: false,
      error: { code: "ipc_unavailable", message_key: "error.ipc.unavailable", details: {} },
    });
  });

  test("stores and clears search keys through the matching provider command", async () => {
    const calls: string[] = [];
    const store = new SettingsStore({
      api: {
        setProwlarrKey: (key) => {
          calls.push(`set-prowlarr:${key}`);
          return Promise.resolve();
        },
        clearProwlarrKey: () => {
          calls.push("clear-prowlarr");
          return Promise.resolve();
        },
        setTorznabKey: (key) => {
          calls.push(`set-torznab:${key}`);
          return Promise.resolve();
        },
        clearTorznabKey: () => {
          calls.push("clear-torznab");
          return Promise.resolve();
        },
      },
      applyAppearance: vi.fn(),
      reportError: vi.fn(),
    });

    await expect(store.setSearchKey("prowlarr", "secret-key")).resolves.toEqual({ ok: true });
    await expect(store.setSearchKey("torznab", "torznab-key")).resolves.toEqual({ ok: true });
    await expect(store.clearSearchKey("prowlarr")).resolves.toEqual({ ok: true });
    await expect(store.clearSearchKey("torznab")).resolves.toEqual({ ok: true });
    expect(calls).toEqual([
      "set-prowlarr:secret-key",
      "set-torznab:torznab-key",
      "clear-prowlarr",
      "clear-torznab",
    ]);
  });

  test("reports key write failures and keeps test-connection failures inline", async () => {
    const failure = invalidRequest("api_key", "empty");
    const reportError = vi.fn();
    const store = new SettingsStore({
      api: {
        setTorznabKey: () => Promise.reject(failure),
        testProwlarrConnection: () => Promise.reject(new Error("transport")),
        testTorznabConnection: () =>
          Promise.resolve<ConnectionInfoDto_Serialize>({
            appName: "Torznab",
            version: "1.0",
            instanceName: null,
          }),
      },
      applyAppearance: vi.fn(),
      reportError,
    });

    await expect(store.setSearchKey("torznab", "")).resolves.toEqual({ ok: false, error: failure });
    expect(reportError).toHaveBeenCalledWith(failure);

    const testFailure = await store.testSearchConnection("prowlarr");
    expect(testFailure).toEqual({
      ok: false,
      error: { code: "ipc_unavailable", message_key: "error.ipc.unavailable", details: {} },
    });
    const testOk = await store.testSearchConnection("torznab");
    expect(testOk).toEqual({
      ok: true,
      info: { appName: "Torznab", version: "1.0", instanceName: null },
    });
  });

  test("saves desktop preferences and reports autostart failures without mutating settings", async () => {
    const base = settingsFixture();
    const updated: SettingsDto = {
      ...base,
      desktop: { startOnLogin: true, hideToTrayOnClose: true },
    };
    const failure: AppError = {
      code: "desktop_autostart_failed",
      message_key: "error.desktop.autostart_failed",
      details: { rule: "os_error" },
    };
    const setDesktopSettings = vi
      .fn<(desktop: DesktopSettingsDto) => Promise<SettingsDto>>()
      .mockResolvedValueOnce(updated)
      .mockRejectedValueOnce(failure);
    const reportError = vi.fn();
    const store = new SettingsStore({
      api: { setDesktopSettings },
      applyAppearance: vi.fn(),
      reportError,
    });
    store.settings = base;

    const saved = await store.saveDesktop({ startOnLogin: true, hideToTrayOnClose: true });
    expect(saved).toEqual({ ok: true, settings: updated });
    expect(store.settings?.desktop).toEqual({ startOnLogin: true, hideToTrayOnClose: true });

    const rejected = await store.saveDesktop({ startOnLogin: false, hideToTrayOnClose: true });
    expect(rejected).toEqual({ ok: false, error: failure });
    expect(reportError).toHaveBeenCalledWith(failure);
    expect(store.settings?.desktop).toEqual({ startOnLogin: true, hideToTrayOnClose: true });
  });

  test("saves mobile transfer preferences and reports failures without mutating settings", async () => {
    const base = settingsFixture();
    const updated: SettingsDto = {
      ...base,
      mobile: { wifiOnly: true, batteryAware: true },
    };
    const failure: AppError = {
      code: "mobile_unavailable",
      message_key: "error.mobile.unavailable",
      details: { rule: "controller" },
    };
    const setMobileSettings = vi
      .fn<(mobile: MobileSettingsDto_Deserialize) => Promise<SettingsDto>>()
      .mockResolvedValueOnce(updated)
      .mockRejectedValueOnce(failure);
    const reportError = vi.fn();
    const store = new SettingsStore({
      api: { setMobileSettings },
      applyAppearance: vi.fn(),
      reportError,
    });
    store.settings = base;

    const saved = await store.saveMobile({ wifiOnly: true, batteryAware: true });
    expect(saved).toEqual({ ok: true, settings: updated });
    expect(setMobileSettings).toHaveBeenCalledWith({ wifiOnly: true, batteryAware: true });
    expect(store.settings?.mobile).toEqual({ wifiOnly: true, batteryAware: true });

    const rejected = await store.saveMobile({ wifiOnly: false, batteryAware: true });
    expect(rejected).toEqual({ ok: false, error: failure });
    expect(reportError).toHaveBeenCalledWith(failure);
    expect(store.settings?.mobile).toEqual({ wifiOnly: true, batteryAware: true });
  });

  test("loads mobile status and requests permissions with inline outcomes", async () => {
    const status = mobileStatusFixture();
    const updated = mobileStatusFixture({
      permissions: { notifications: "granted", localNetwork: "prompt-with-rationale" },
    });
    const failure: AppError = {
      code: "mobile_permission_failed",
      message_key: "error.mobile.permission_failed",
      details: { rule: "busy" },
    };
    const getMobileStatus = vi
      .fn<() => Promise<MobileStatusDto_Serialize>>()
      .mockResolvedValueOnce(status)
      .mockRejectedValueOnce(failure);
    const requestMobilePermission = vi
      .fn<(permission: MobilePermissionDto) => Promise<MobileStatusDto_Serialize>>()
      .mockResolvedValueOnce(updated)
      .mockRejectedValueOnce(failure);
    const reportError = vi.fn();
    const store = new SettingsStore({
      api: { getMobileStatus, requestMobilePermission },
      applyAppearance: vi.fn(),
      reportError,
    });

    await expect(store.loadMobileStatus()).resolves.toEqual({ ok: true, status });
    await expect(store.loadMobileStatus()).resolves.toEqual({ ok: false, error: failure });
    await expect(store.requestMobilePermission("local_network")).resolves.toEqual({
      ok: true,
      status: updated,
    });
    await expect(store.requestMobilePermission("notifications")).resolves.toEqual({
      ok: false,
      error: failure,
    });
    expect(requestMobilePermission).toHaveBeenNthCalledWith(1, "local_network");
    expect(requestMobilePermission).toHaveBeenNthCalledWith(2, "notifications");
    expect(reportError).not.toHaveBeenCalled();
  });
});
