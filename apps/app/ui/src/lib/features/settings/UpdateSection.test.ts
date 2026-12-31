import "@testing-library/jest-dom/vitest";

import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/svelte";
import { afterEach, describe, expect, test, vi } from "vitest";

import { formatBytes } from "#lib/format.ts";
import { t } from "#lib/i18n/index.svelte.ts";
import {
  IPC_PROTOCOL_VERSION,
  type AppError,
  type SettingsDto,
  type UpdateSettingsDto,
  type UpdateStatusDto_Serialize,
  type UpdateSubscription,
} from "#lib/ipc/index.ts";
import { SettingsStore } from "#lib/state/settings.svelte.ts";
import { UpdateStore } from "#lib/state/update.svelte.ts";

import UpdateSection from "./UpdateSection.svelte";

function status(overrides: Partial<UpdateStatusDto_Serialize> = {}): UpdateStatusDto_Serialize {
  return {
    phase: "disabled",
    currentVersion: "0.1.0",
    availableVersion: null,
    releaseNotes: null,
    releaseDate: null,
    downloadedBytes: 0,
    totalBytes: null,
    error: null,
    ...overrides,
  };
}

function envelope(seq: number, payload: unknown): unknown {
  return {
    protocolVersion: IPC_PROTOCOL_VERSION,
    seq,
    emittedAtMs: 1_798_425_600_000,
    payload,
  };
}

function snapshotEnvelope(seq: number, value: UpdateStatusDto_Serialize): unknown {
  return envelope(seq, { type: "snapshot", status: value });
}

function statusEnvelope(seq: number, value: UpdateStatusDto_Serialize): unknown {
  return envelope(seq, { type: "status", status: value });
}

function settingsFixture(update: UpdateSettingsDto): SettingsDto {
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
    mobile: { wifiOnly: false, batteryAware: false },
    update,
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

function setup(
  options: {
    persisted?: UpdateSettingsDto;
    setUpdateSettings?: (update: UpdateSettingsDto) => Promise<SettingsDto>;
    checkForUpdate?: () => Promise<UpdateStatusDto_Serialize>;
    downloadAndInstallUpdate?: () => Promise<UpdateStatusDto_Serialize>;
    cancelUpdate?: () => Promise<UpdateStatusDto_Serialize>;
  } = {},
) {
  const persisted = options.persisted ?? { enabled: false, channel: "stable" };
  const handlers: Array<(envelope: unknown) => void> = [];
  const subscribeUpdate = vi.fn((handler: (envelope: unknown) => void) => {
    handlers.push(handler);
    return Promise.resolve<UpdateSubscription>({ snapshot: status(), close: vi.fn() });
  });
  const setUpdateSettings = vi.fn<(update: UpdateSettingsDto) => Promise<SettingsDto>>(
    options.setUpdateSettings ?? ((update) => Promise.resolve(settingsFixture(update))),
  );
  const checkForUpdate = vi.fn<() => Promise<UpdateStatusDto_Serialize>>(
    options.checkForUpdate ?? (() => Promise.resolve(status({ phase: "checking" }))),
  );
  const downloadAndInstallUpdate = vi.fn<() => Promise<UpdateStatusDto_Serialize>>(
    options.downloadAndInstallUpdate ?? (() => Promise.resolve(status({ phase: "downloading" }))),
  );
  const cancelUpdate = vi.fn<() => Promise<UpdateStatusDto_Serialize>>(
    options.cancelUpdate ?? (() => Promise.resolve(status())),
  );

  const store = new SettingsStore({
    api: { setUpdateSettings },
    reportError: vi.fn(),
  });
  store.settings = settingsFixture(persisted);

  const updater = new UpdateStore({
    api: { subscribeUpdate, checkForUpdate, downloadAndInstallUpdate, cancelUpdate },
    reportError: vi.fn(),
    reconnectDelayMs: 1_000_000,
  });

  return {
    store,
    updater,
    handlers,
    subscribeUpdate,
    setUpdateSettings,
    checkForUpdate,
    downloadAndInstallUpdate,
    cancelUpdate,
  };
}

async function emitInitial(
  handlers: Array<(envelope: unknown) => void>,
  value: UpdateStatusDto_Serialize,
): Promise<void> {
  await waitFor(() => {
    expect(handlers).toHaveLength(1);
  });
  handlers[0]?.(snapshotEnvelope(1, value));
}

afterEach(() => {
  cleanup();
});

describe("UpdateSection", () => {
  test("shows loading before the snapshot, then the truthful disabled status and rollback guidance", async () => {
    const { store, updater, handlers } = setup();
    render(UpdateSection, { props: { store, updater } });

    expect(screen.getByTestId("settings-section-update")).toBeInTheDocument();
    await waitFor(() => {
      expect(handlers).toHaveLength(1);
    });
    expect(screen.getByTestId("settings-update-loading")).toHaveTextContent(
      t("settings.update.loading"),
    );
    expect(screen.queryByTestId("settings-update-current")).toBeNull();

    handlers[0]?.(snapshotEnvelope(1, status()));
    await waitFor(() => {
      expect(screen.getByTestId("settings-update-current")).toHaveTextContent(
        t("settings.update.currentVersion", { version: "0.1.0" }),
      );
    });
    expect(screen.getByTestId("settings-update-phase")).toHaveTextContent(
      t("settings.update.disabled"),
    );
    expect(screen.getByRole("button", { name: t("settings.update.check") })).toBeDisabled();
    expect(screen.getByTestId("settings-update-rollback")).toHaveTextContent(
      t("settings.update.rollbackBody"),
    );
  });

  test("saves enable and channel changes optimistically with busy controls", async () => {
    const pending = deferred<SettingsDto>();
    const setUpdateSettings = vi.fn<(update: UpdateSettingsDto) => Promise<SettingsDto>>(
      () => pending.promise,
    );
    const { store, updater, handlers } = setup({
      persisted: { enabled: false, channel: "stable" },
      setUpdateSettings,
    });
    render(UpdateSection, { props: { store, updater } });
    await emitInitial(handlers, status());

    const enable = screen.getByRole("switch", { name: t("settings.update.enable") });
    const stable = screen.getByRole("radio", { name: t("settings.update.channel.stable") });
    const beta = screen.getByRole("radio", { name: t("settings.update.channel.beta") });
    expect(enable).toHaveAttribute("aria-checked", "false");
    expect(stable).toBeChecked();
    expect(beta).toBeDisabled();

    await fireEvent.click(enable);
    expect(setUpdateSettings).toHaveBeenCalledWith({ enabled: true, channel: "stable" });
    expect(enable).toHaveAttribute("aria-checked", "true");
    expect(enable).toBeDisabled();
    expect(beta).toBeDisabled();
    expect(screen.getByTestId("settings-status-update")).toHaveTextContent(t("settings.saving"));

    pending.resolve(settingsFixture({ enabled: true, channel: "stable" }));
    await waitFor(() => {
      expect(screen.getByTestId("settings-status-update")).toHaveTextContent(t("settings.saved"));
    });
    expect(enable).not.toBeDisabled();
    expect(beta).not.toBeDisabled();

    setUpdateSettings.mockResolvedValueOnce(settingsFixture({ enabled: true, channel: "beta" }));
    await fireEvent.click(beta);
    await waitFor(() => {
      expect(setUpdateSettings).toHaveBeenLastCalledWith({ enabled: true, channel: "beta" });
    });
    await waitFor(() => {
      expect(beta).toBeChecked();
    });
  });

  test("reverts a failed preference change and shows the rule message", async () => {
    const failure: AppError = {
      code: "invalid_request",
      message_key: "error.ipc.invalid_request",
      details: { field: "channel", rule: "invalid" },
    };
    const setUpdateSettings = vi.fn<(update: UpdateSettingsDto) => Promise<SettingsDto>>(() =>
      Promise.reject(failure),
    );
    const { store, updater, handlers } = setup({
      persisted: { enabled: false, channel: "stable" },
      setUpdateSettings,
    });
    render(UpdateSection, { props: { store, updater } });
    await emitInitial(handlers, status());

    const enable = screen.getByRole("switch", { name: t("settings.update.enable") });
    await fireEvent.click(enable);

    await waitFor(() => {
      expect(screen.getByTestId("settings-error-update")).toHaveTextContent(
        t("error.rule.invalid"),
      );
    });
    expect(enable).toHaveAttribute("aria-checked", "false");
    expect(enable).not.toBeDisabled();
    expect(screen.getByTestId("settings-status-update")).toHaveTextContent("");
    expect(store.settings?.update).toEqual({ enabled: false, channel: "stable" });
  });

  test("renders release notes as text, tracks download progress, and cancels", async () => {
    const hostileNotes = `<img src=x onerror="window.__swarmUpdateXss=1">\nSecond line`;
    const downloadAndInstallUpdate = vi.fn<() => Promise<UpdateStatusDto_Serialize>>(() =>
      Promise.resolve(
        status({
          phase: "downloading",
          availableVersion: "2.0.0",
          downloadedBytes: 0,
          totalBytes: 1000,
        }),
      ),
    );
    const cancelUpdate = vi.fn<() => Promise<UpdateStatusDto_Serialize>>(() =>
      Promise.resolve(
        status({
          phase: "available",
          availableVersion: "2.0.0",
          downloadedBytes: 0,
          totalBytes: null,
        }),
      ),
    );
    const { store, updater, handlers } = setup({
      persisted: { enabled: true, channel: "stable" },
      downloadAndInstallUpdate,
      cancelUpdate,
    });
    render(UpdateSection, { props: { store, updater } });
    await emitInitial(
      handlers,
      status({
        phase: "available",
        availableVersion: "2.0.0",
        releaseNotes: hostileNotes,
        releaseDate: "2026-01-02T00:00:00Z",
      }),
    );

    await waitFor(() => {
      expect(screen.getByTestId("settings-update-phase")).toHaveTextContent(
        t("settings.update.available", { version: "2.0.0" }),
      );
    });
    expect(screen.getByTestId("settings-update-release-notes").textContent).toBe(hostileNotes);
    expect(screen.getByTestId("settings-update-release-notes").querySelector("img")).toBeNull();
    expect(screen.getByTestId("settings-update-release-date")).toBeInTheDocument();
    expect(screen.getByRole("button", { name: t("settings.update.check") })).not.toBeDisabled();

    const download = screen.getByRole("button", { name: t("settings.update.download") });
    await fireEvent.click(download);
    expect(downloadAndInstallUpdate).toHaveBeenCalledTimes(1);

    const expectedInitialProgress = t("settings.update.progress", {
      downloaded: formatBytes(0),
      total: formatBytes(1000),
    });
    await waitFor(() => {
      expect(screen.getByTestId("settings-update-progress")).toHaveTextContent(
        expectedInitialProgress,
      );
    });
    expect(screen.getByRole("progressbar")).toHaveAttribute("aria-valuenow", "0");

    handlers[0]?.(
      statusEnvelope(
        2,
        status({
          phase: "downloading",
          availableVersion: "2.0.0",
          downloadedBytes: 500,
          totalBytes: 1000,
        }),
      ),
    );
    await waitFor(() => {
      expect(screen.getByTestId("settings-update-progress")).toHaveTextContent(
        t("settings.update.progress", {
          downloaded: formatBytes(500),
          total: formatBytes(1000),
        }),
      );
    });
    expect(screen.getByRole("progressbar")).toHaveAttribute("aria-valuenow", "50");

    handlers[0]?.(
      statusEnvelope(
        3,
        status({
          phase: "downloading",
          availableVersion: "2.0.0",
          downloadedBytes: 600,
          totalBytes: null,
        }),
      ),
    );
    await waitFor(() => {
      expect(screen.getByTestId("settings-update-progress")).toHaveTextContent(
        t("settings.update.progressUnknownTotal", { downloaded: formatBytes(600) }),
      );
    });
    expect(screen.getByRole("progressbar")).toHaveAttribute("data-state", "indeterminate");

    await fireEvent.click(screen.getByRole("button", { name: t("settings.update.cancel") }));
    expect(cancelUpdate).toHaveBeenCalledTimes(1);
    await waitFor(() => {
      expect(screen.getByTestId("settings-update-phase")).toHaveTextContent(
        t("settings.update.available", { version: "2.0.0" }),
      );
    });
  });

  test("keeps action failures inline and reports the error phase explanation", async () => {
    const failure: AppError = {
      code: "update_check_failed",
      message_key: "error.update.check_failed",
      details: { rule: "busy" },
    };
    const checkForUpdate = vi.fn<() => Promise<UpdateStatusDto_Serialize>>(() =>
      Promise.reject(failure),
    );
    const { store, updater, handlers } = setup({
      persisted: { enabled: true, channel: "stable" },
      checkForUpdate,
    });
    render(UpdateSection, { props: { store, updater } });
    await emitInitial(handlers, status({ phase: "idle" }));

    const check = screen.getByRole("button", { name: t("settings.update.check") });
    await waitFor(() => {
      expect(check).not.toBeDisabled();
    });
    await fireEvent.click(check);
    expect(checkForUpdate).toHaveBeenCalledTimes(1);
    await waitFor(() => {
      expect(screen.getByTestId("settings-update-action-error")).toHaveTextContent(
        t("error.rule.busy"),
      );
    });
    expect(screen.getByTestId("settings-update-phase")).toHaveTextContent(
      t("settings.update.idle"),
    );

    handlers[0]?.(
      statusEnvelope(
        2,
        status({
          phase: "error",
          error: {
            code: "update_download_failed",
            message_key: "error.update.download_failed",
            details: { rule: "signature" },
          },
        }),
      ),
    );
    await waitFor(() => {
      expect(screen.getByTestId("settings-update-error")).toHaveTextContent(
        t("error.rule.signature"),
      );
    });
    expect(screen.getByTestId("settings-update-phase")).toHaveTextContent(
      t("settings.update.error"),
    );
    expect(screen.getByRole("button", { name: t("settings.update.check") })).not.toBeDisabled();
  });
});
