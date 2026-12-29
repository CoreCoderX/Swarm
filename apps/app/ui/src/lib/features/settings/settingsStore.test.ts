import { describe, expect, test, vi } from "vitest";

import type {
  AppError,
  LabelDto,
  QueueLimitsDto,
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
});
