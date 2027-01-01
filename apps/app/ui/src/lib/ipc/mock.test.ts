import { clearMocks } from "@tauri-apps/api/mocks";
import { afterEach, beforeEach, describe, expect, test, vi } from "vitest";

import { invoke } from "@tauri-apps/api/core";

import {
  IPC_PROTOCOL_VERSION,
  addTorrent,
  cancelSearch,
  cancelUpdate,
  checkForUpdate,
  clearProwlarrKey,
  downloadAndInstallUpdate,
  downloadSearchResult,
  formatError,
  getAppPlatform,
  getDynamicColor,
  getMobileStatus,
  getSafeAreaInsets,
  getSearchProviders,
  getSettings,
  getUpdateStatus,
  listTorrents,
  pauseTorrent,
  removeTorrent,
  requestMobilePermission,
  runSampleRoundtrip,
  runSearch,
  setCoreViewport,
  setDesktopLabels,
  setDesktopSettings,
  setMobileSettings,
  setNetworkSettings,
  setProwlarrKey,
  setSearchSettings,
  setTorznabKey,
  setUpdateSettings,
  subscribeCore,
  subscribeExternalSources,
  subscribeUpdate,
  testProwlarrConnection,
  testTorznabConnection,
  toAppError,
  type CoreDeltaDto_Serialize,
  type CoreStreamEvent_Serialize,
  type EventEnvelope,
} from "./index";
import { installMockIpc } from "./mock";

const VALID_LABEL_LIMIT = 64;

async function rejection(request: { label: string; increment: number }): Promise<unknown> {
  try {
    await runSampleRoundtrip(request);
  } catch (error) {
    return error;
  }
  throw new Error("expected the mock command to reject");
}

function magnetUri(hash: string, name: string): string {
  return `magnet:?xt=urn:btih:${hash}&dn=${encodeURIComponent(name)}`;
}

async function addMagnet(hash: string, name: string): Promise<void> {
  await addTorrent({
    sourceKind: "magnet",
    source: magnetUri(hash, name),
    trackers: [],
    forceStart: false,
  });
}

function deltaFrom(envelope: EventEnvelope<CoreStreamEvent_Serialize>): CoreDeltaDto_Serialize {
  if (envelope.payload.type !== "delta") {
    throw new Error("expected a delta envelope");
  }
  return envelope.payload.delta;
}

beforeEach(() => {
  installMockIpc();
});

afterEach(() => {
  clearMocks();
  vi.useRealTimers();
});

describe("dev mock IPC", () => {
  test("mirrors the sample round-trip stream and response", async () => {
    const run = await runSampleRoundtrip({ label: "swarm", increment: 7 });

    expect(run.attempts).toBe(1);
    expect(run.events).toBe(2);
    expect(run.rejection).toBeNull();
    expect(run.projection).toEqual({
      status: "current",
      label: "swarm",
      counter: 7,
      lastSeq: 2,
    });
    expect(run.response).toEqual({
      label: "swarm",
      counter: 7,
      snapshotSeq: 1,
      deltaSeq: 2,
    });
  });

  test.each([
    [
      { label: "", increment: 7 },
      { field: "label", rule: "empty" },
    ],
    [
      { label: "   ", increment: 7 },
      { field: "label", rule: "empty" },
    ],
    [
      { label: "a".repeat(VALID_LABEL_LIMIT + 1), increment: 7 },
      { field: "label", rule: "too_long", limit: "64" },
    ],
    [
      { label: "line\nbreak", increment: 7 },
      { field: "label", rule: "control_character" },
    ],
    [
      { label: "swarm", increment: 0 },
      { field: "increment", rule: "out_of_range", min: "1", max: "1000" },
    ],
    [
      { label: "swarm", increment: 1001 },
      { field: "increment", rule: "out_of_range", min: "1", max: "1000" },
    ],
    [
      { label: "swarm", increment: 1.5 },
      { field: "increment", rule: "out_of_range", min: "1", max: "1000" },
    ],
  ])("rejects %o with the Rust error envelope", async (request, details) => {
    const error = await rejection(request);

    expect(error).toEqual({
      code: "invalid_request",
      message_key: "error.ipc.invalid_request",
      details,
    });
    expect(formatError(error)).toBe("The request was not valid.");
  });

  test("counts label length in Unicode scalar values", async () => {
    const label = "\u{1f600}".repeat(VALID_LABEL_LIMIT);
    expect(label.length).toBeGreaterThan(VALID_LABEL_LIMIT);

    const run = await runSampleRoundtrip({ label, increment: 1 });

    expect(run.projection.label).toBe(label);
    expect(run.projection.counter).toBe(1);
  });

  test("accepts the boundary increment and label length", async () => {
    const label = "x".repeat(VALID_LABEL_LIMIT);
    const run = await runSampleRoundtrip({ label, increment: 1000 });

    expect(run.projection).toEqual({
      status: "current",
      label,
      counter: 1000,
      lastSeq: 2,
    });
  });

  test("normalizes unknown commands to an unavailable transport error", async () => {
    const caught = await invoke("not_a_real_command").catch((error: unknown) => error);

    expect(caught).toBeInstanceOf(Error);
    expect(toAppError(caught)).toEqual({
      code: "ipc_unavailable",
      message_key: "error.ipc.unavailable",
      details: {},
    });
  });

  test("search defaults, Internet Archive results, and query validation mirror the core", async () => {
    const infos = await getSearchProviders();
    expect(infos.find((info) => info.provider === "internet_archive")).toMatchObject({
      enabled: true,
      ready: true,
    });
    expect(infos.find((info) => info.provider === "torrents_csv")).toMatchObject({
      enabled: false,
      ready: false,
    });
    expect(infos.find((info) => info.provider === "prowlarr")).toMatchObject({
      enabled: false,
      ready: false,
      keyConfigured: false,
    });
    expect(infos.find((info) => info.provider === "torznab")).toMatchObject({
      enabled: false,
      ready: false,
      keyConfigured: false,
    });
    const settings = await getSettings();
    expect(settings.search).toEqual({
      torrentsCsvEnabled: false,
      internetArchiveEnabled: true,
      prowlarrEnabled: false,
      prowlarrUrl: null,
      torznabEnabled: false,
      torznabUrl: null,
    });

    const response = await runSearch({ query: "  ubuntu  ", providers: [] });
    expect(response.query).toBe("ubuntu");
    expect(response.partial).toBe(false);
    expect(response.providers).toHaveLength(4);
    expect(response.providers.find((entry) => entry.provider === "internet_archive")).toMatchObject(
      { state: "ok", resultCount: 3 },
    );
    expect(response.providers.find((entry) => entry.provider === "torrents_csv")).toMatchObject({
      state: "disabled",
    });
    expect(response.releases).toHaveLength(3);
    for (const release of response.releases) {
      expect(release.provider).toBe("internet_archive");
      expect(release.infoHash).toBeNull();
      expect(release.isMagnet).toBe(false);
      expect(release.sizeBytes).not.toBeNull();
      expect(release.publishedUnixSecs).not.toBeNull();
    }

    const empty = await runSearch({ query: "empty shelf", providers: [] });
    expect(empty.releases).toHaveLength(0);
    expect(empty.providers.find((entry) => entry.provider === "internet_archive")).toMatchObject({
      state: "ok",
      resultCount: 0,
    });

    const hostile = await runSearch({ query: "hostile archive", providers: [] });
    expect(hostile.releases.some((release) => release.title.includes("<img"))).toBe(true);

    await expect(runSearch({ query: "   ", providers: [] })).rejects.toMatchObject({
      code: "search_invalid_query",
      message_key: "error.search.invalid_query",
      details: { field: "query", rule: "empty" },
    });
    await expect(runSearch({ query: "bad\u0007query", providers: [] })).rejects.toMatchObject({
      code: "search_invalid_query",
      details: { field: "query", rule: "control_character" },
    });
    await expect(runSearch({ query: "x".repeat(129), providers: [] })).rejects.toMatchObject({
      code: "search_invalid_query",
      details: { field: "query", rule: "too_long" },
    });
    await expect(runSearch({ query: "x", providers: ["bogus"] })).rejects.toMatchObject({
      code: "invalid_request",
      details: { field: "providers", rule: "invalid" },
    });
    await expect(runSearch({ query: "unavailable archive", providers: [] })).rejects.toMatchObject({
      code: "search_unavailable",
    });
  });

  test("api keys stay write-only and search settings validate URLs before saving", async () => {
    await expect(setProwlarrKey("")).rejects.toMatchObject({
      code: "invalid_request",
      details: { field: "api_key", rule: "empty" },
    });
    await expect(setProwlarrKey("a".repeat(1025))).rejects.toMatchObject({
      code: "invalid_request",
      details: { field: "api_key", rule: "too_long" },
    });
    await expect(setProwlarrKey(" leading")).rejects.toMatchObject({
      code: "invalid_request",
      details: { field: "api_key", rule: "invalid_character" },
    });

    const secret = "super-secret-prowlarr-key-123";
    await setProwlarrKey(secret);
    await setTorznabKey("torznab-secret-456");

    let infos = await getSearchProviders();
    expect(infos.find((info) => info.provider === "prowlarr")?.keyConfigured).toBe(true);
    expect(infos.find((info) => info.provider === "torznab")?.keyConfigured).toBe(true);
    expect(JSON.stringify(infos)).not.toContain(secret);
    expect(JSON.stringify(infos)).not.toContain("torznab-secret-456");
    expect(JSON.stringify(await getSettings())).not.toContain(secret);

    await expect(testProwlarrConnection()).rejects.toMatchObject({
      code: "invalid_request",
      details: { field: "prowlarr_url", rule: "required" },
    });
    await expect(testTorznabConnection()).rejects.toMatchObject({
      code: "invalid_request",
      details: { field: "torznab_url", rule: "required" },
    });

    await expect(
      setSearchSettings({
        torrentsCsvEnabled: false,
        internetArchiveEnabled: true,
        prowlarrEnabled: false,
        prowlarrUrl: "ftp://127.0.0.1:9696",
        torznabEnabled: false,
        torznabUrl: null,
      }),
    ).rejects.toMatchObject({
      code: "invalid_request",
      details: { field: "prowlarr_url", rule: "scheme" },
    });
    await expect(
      setSearchSettings({
        torrentsCsvEnabled: false,
        internetArchiveEnabled: true,
        prowlarrEnabled: false,
        prowlarrUrl: "http://127.0.0.1:9696/?apikey=leak",
        torznabEnabled: false,
        torznabUrl: null,
      }),
    ).rejects.toMatchObject({
      code: "invalid_request",
      details: { field: "prowlarr_url", rule: "query_or_fragment" },
    });
    await expect(
      setSearchSettings({
        torrentsCsvEnabled: false,
        internetArchiveEnabled: true,
        prowlarrEnabled: true,
        prowlarrUrl: "   ",
        torznabEnabled: false,
        torznabUrl: null,
      }),
    ).rejects.toMatchObject({
      code: "invalid_request",
      details: { field: "prowlarr_url", rule: "required" },
    });

    const saved = await setSearchSettings({
      torrentsCsvEnabled: true,
      internetArchiveEnabled: true,
      prowlarrEnabled: true,
      prowlarrUrl: "  http://127.0.0.1:9696  ",
      torznabEnabled: true,
      torznabUrl: "https://indexer.example.test/api",
    });
    expect(saved.search).toEqual({
      torrentsCsvEnabled: true,
      internetArchiveEnabled: true,
      prowlarrEnabled: true,
      prowlarrUrl: "http://127.0.0.1:9696",
      torznabEnabled: true,
      torznabUrl: "https://indexer.example.test/api",
    });

    const prowlarr = await testProwlarrConnection();
    expect(prowlarr.appName).toBe("Prowlarr");
    expect(JSON.stringify(prowlarr)).not.toContain(secret);
    const torznab = await testTorznabConnection();
    expect(torznab.appName).toBe("Torznab");

    await clearProwlarrKey();
    infos = await getSearchProviders();
    expect(infos.find((info) => info.provider === "prowlarr")?.keyConfigured).toBe(false);
    expect(infos.find((info) => info.provider === "torznab")?.keyConfigured).toBe(true);
  });

  test("partial failures, shared infohash results, downloads, and cancellation", async () => {
    await setSearchSettings({
      torrentsCsvEnabled: true,
      internetArchiveEnabled: true,
      prowlarrEnabled: false,
      prowlarrUrl: null,
      torznabEnabled: true,
      torznabUrl: "https://indexer.example.test/api",
    });

    const partial = await runSearch({ query: "partial archive", providers: [] });
    expect(partial.partial).toBe(true);
    expect(partial.providers.find((entry) => entry.provider === "torrents_csv")).toMatchObject({
      state: "failed",
      code: "search_rate_limited",
      retryAfterSecs: 30,
    });
    expect(partial.providers.find((entry) => entry.provider === "torznab")).toMatchObject({
      state: "failed",
      code: "search_rate_limited",
    });
    expect(partial.providers.find((entry) => entry.provider === "internet_archive")).toMatchObject({
      state: "ok",
      resultCount: 3,
    });
    expect(partial.releases.every((release) => release.provider === "internet_archive")).toBe(true);

    const combined = await runSearch({ query: "ubuntu", providers: [] });
    expect(combined.partial).toBe(false);
    const torrents = combined.releases.filter((release) => release.provider === "torrents_csv");
    const torznab = combined.releases.filter((release) => release.provider === "torznab");
    expect(torrents).toHaveLength(3);
    expect(torznab).toHaveLength(3);
    expect(torrents[0]?.infoHash).toBe(torznab[0]?.infoHash);

    const iaRelease = combined.releases.find((release) => release.provider === "internet_archive");
    expect(iaRelease).toBeDefined();
    if (iaRelease === undefined) {
      return;
    }
    const added = await downloadSearchResult("internet_archive", iaRelease.resultId);
    expect(added.infoHash).toMatch(/^[0-9a-f]{40}$/u);
    const torrentsAfter = await listTorrents();
    expect(torrentsAfter.some((torrent) => torrent.infoHash === added.infoHash)).toBe(true);

    await expect(downloadSearchResult("prowlarr", "missing")).rejects.toMatchObject({
      code: "search_download_failed",
      details: { reason: "result_not_found" },
    });

    await setSearchSettings({
      torrentsCsvEnabled: false,
      internetArchiveEnabled: true,
      prowlarrEnabled: false,
      prowlarrUrl: null,
      torznabEnabled: false,
      torznabUrl: "https://indexer.example.test/api",
    });
    const torrentsRelease = torrents[0];
    expect(torrentsRelease).toBeDefined();
    if (torrentsRelease === undefined) {
      return;
    }
    await expect(
      downloadSearchResult("torrents_csv", torrentsRelease.resultId),
    ).rejects.toMatchObject({
      code: "search_download_failed",
      details: { reason: "provider_disabled" },
    });

    const slow = runSearch({ query: "slow archive", providers: [] });
    await cancelSearch();
    await expect(slow).rejects.toMatchObject({ code: "search_cancelled" });
  });

  test("desktop settings, shell labels, platform, and external-source snapshot mirror the shell", async () => {
    const settings = await getSettings();
    expect(settings.desktop).toEqual({ startOnLogin: false, hideToTrayOnClose: false });
    await expect(getAppPlatform()).resolves.toBe("desktop");

    const updated = await setDesktopSettings({ startOnLogin: true, hideToTrayOnClose: true });
    expect(updated.desktop).toEqual({ startOnLogin: true, hideToTrayOnClose: true });
    expect((await getSettings()).desktop).toEqual({ startOnLogin: true, hideToTrayOnClose: true });
    await expect(
      invoke("settings_set_desktop", {
        desktop: { startOnLogin: "yes", hideToTrayOnClose: false },
      }),
    ).rejects.toMatchObject({
      code: "invalid_request",
      details: { field: "start_on_login", rule: "invalid" },
    });
    await expect(
      invoke("settings_set_desktop", { desktop: { startOnLogin: false } }),
    ).rejects.toMatchObject({
      code: "invalid_request",
      details: { field: "hide_to_tray_on_close", rule: "invalid" },
    });
    await expect(invoke("settings_set_desktop", { desktop: "invalid" })).rejects.toMatchObject({
      code: "invalid_request",
      details: { field: "start_on_login", rule: "invalid" },
    });

    const labels = {
      trayTooltip: "Swarm",
      trayShow: "Show Swarm",
      trayQuit: "Quit Swarm",
      notificationTitle: "Download complete",
      notificationBody: "{name} finished downloading.",
    };
    await expect(setDesktopLabels(labels)).resolves.toBeUndefined();
    await expect(setDesktopLabels({ ...labels, trayTooltip: "  " })).rejects.toMatchObject({
      code: "invalid_request",
      details: { field: "tray_tooltip", rule: "empty" },
    });
    await expect(setDesktopLabels({ ...labels, trayShow: "x".repeat(121) })).rejects.toMatchObject({
      code: "invalid_request",
      details: { field: "tray_show", rule: "too_long" },
    });
    await expect(
      setDesktopLabels({ ...labels, notificationTitle: "x".repeat(241) }),
    ).rejects.toMatchObject({
      code: "invalid_request",
      details: { field: "notification_title", rule: "too_long" },
    });
    await expect(
      setDesktopLabels({ ...labels, notificationBody: "bad\nline" }),
    ).rejects.toMatchObject({
      code: "invalid_request",
      details: { field: "notification_body", rule: "control_chars" },
    });
    await expect(
      invoke("desktop_set_labels", { labels: { ...labels, trayQuit: 7 } }),
    ).rejects.toMatchObject({
      code: "invalid_request",
      details: { field: "tray_quit", rule: "invalid" },
    });

    const received: unknown[] = [];
    const subscription = await subscribeExternalSources((envelope) => received.push(envelope));
    expect(received).toHaveLength(1);
    expect(received[0]).toMatchObject({
      protocolVersion: IPC_PROTOCOL_VERSION,
      seq: 1,
      emittedAtMs: expect.any(Number),
      payload: { type: "snapshot", pending: [] },
    });
    subscription.close();
  });

  test("mobile settings, status, and permission failures mirror the shell", async () => {
    const settings = await getSettings();
    expect(settings.mobile).toEqual({ wifiOnly: false, batteryAware: false });

    const updated = await setMobileSettings({ wifiOnly: true, batteryAware: true });
    expect(updated.mobile).toEqual({ wifiOnly: true, batteryAware: true });
    expect((await getSettings()).mobile).toEqual({ wifiOnly: true, batteryAware: true });
    await expect(
      invoke("settings_set_mobile", { mobile: { wifiOnly: true } }),
    ).resolves.toMatchObject({
      mobile: { wifiOnly: true, batteryAware: false },
    });
    await expect(
      invoke("settings_set_mobile", { mobile: { wifiOnly: "yes", batteryAware: false } }),
    ).rejects.toMatchObject({
      code: "invalid_request",
      details: { field: "wifi_only", rule: "invalid" },
    });
    await expect(
      invoke("settings_set_mobile", { mobile: { wifiOnly: false, batteryAware: "yes" } }),
    ).rejects.toMatchObject({
      code: "invalid_request",
      details: { field: "battery_aware", rule: "invalid" },
    });

    await expect(getMobileStatus()).resolves.toEqual({
      supported: false,
      blockers: [],
      network: { connected: false, metered: false, transport: "none" },
      battery: { percent: null, charging: false, saver: false, deviceIdle: false },
      storage: { availableBytes: null, low: false, thresholdBytes: 256 * 1024 * 1024 },
      permissions: { notifications: "unknown", localNetwork: "unknown" },
      foreground: {
        running: false,
        paused: false,
        lastAction: "none",
        timedOut: false,
        lastStartError: "",
      },
    });

    await expect(getSafeAreaInsets()).resolves.toEqual({ top: 0, right: 0, bottom: 0, left: 0 });
    await expect(getDynamicColor()).resolves.toEqual({
      available: false,
      light: null,
      dark: null,
    });

    await expect(requestMobilePermission("notifications")).rejects.toMatchObject({
      code: "mobile_unsupported",
      message_key: "error.mobile.unsupported",
      details: { rule: "not_android" },
    });
    await expect(
      invoke("mobile_request_permission", { permission: "camera" }),
    ).rejects.toMatchObject({
      code: "invalid_request",
      details: { field: "permission", rule: "invalid" },
    });
  });

  test("update settings and fail-closed status mirror the shell", async () => {
    const settings = await getSettings();
    expect(settings.update).toEqual({ enabled: false, channel: "stable" });
    await expect(getUpdateStatus()).resolves.toEqual({
      phase: "disabled",
      currentVersion: "0.1.0",
      availableVersion: null,
      releaseNotes: null,
      releaseDate: null,
      downloadedBytes: 0,
      totalBytes: null,
      error: null,
    });

    await expect(checkForUpdate()).rejects.toMatchObject({
      code: "update_disabled",
      message_key: "error.update.disabled",
      details: { rule: "disabled" },
    });
    await expect(downloadAndInstallUpdate()).rejects.toMatchObject({
      code: "update_disabled",
    });
    await expect(cancelUpdate()).rejects.toMatchObject({ code: "update_disabled" });

    const received: unknown[] = [];
    const subscription = await subscribeUpdate((envelope) => received.push(envelope));
    expect(received).toHaveLength(1);
    expect(received[0]).toMatchObject({
      protocolVersion: IPC_PROTOCOL_VERSION,
      seq: 1,
      emittedAtMs: expect.any(Number),
      payload: { type: "snapshot", status: { phase: "disabled", currentVersion: "0.1.0" } },
    });

    const updated = await setUpdateSettings({ enabled: true, channel: "beta" });
    expect(updated.update).toEqual({ enabled: true, channel: "beta" });
    expect((await getSettings()).update).toEqual({ enabled: true, channel: "beta" });
    expect(received).toHaveLength(2);
    expect(received[1]).toMatchObject({
      seq: 2,
      payload: { type: "status", status: { phase: "unconfigured" } },
    });
    await expect(getUpdateStatus()).resolves.toMatchObject({ phase: "unconfigured" });
    await expect(checkForUpdate()).rejects.toMatchObject({
      code: "update_unconfigured",
      message_key: "error.update.unconfigured",
      details: { rule: "unconfigured" },
    });
    await expect(downloadAndInstallUpdate()).rejects.toMatchObject({
      code: "update_unconfigured",
    });
    await expect(cancelUpdate()).rejects.toMatchObject({ code: "update_unconfigured" });

    // Saving identical settings does not publish a redundant transition.
    await setUpdateSettings({ enabled: true, channel: "beta" });
    expect(received).toHaveLength(2);

    // Changing network settings publishes a status transition like the controller.
    const network = (await getSettings()).network;
    await setNetworkSettings({ ...network, enableUpnp: true });
    expect(received).toHaveLength(3);
    expect(received[2]).toMatchObject({
      seq: 3,
      payload: { type: "status", status: { phase: "unconfigured" } },
    });

    await expect(
      invoke("settings_set_update", { update: { enabled: true, channel: "nightly" } }),
    ).rejects.toMatchObject({
      code: "invalid_request",
      details: { field: "channel", rule: "invalid" },
    });
    await expect(
      invoke("settings_set_update", { update: { enabled: "yes", channel: "stable" } }),
    ).rejects.toMatchObject({
      code: "invalid_request",
      details: { field: "enabled", rule: "invalid" },
    });
    await expect(invoke("settings_set_update", { update: "invalid" })).rejects.toMatchObject({
      code: "invalid_request",
      details: { field: "enabled", rule: "invalid" },
    });

    subscription.close();
  });

  test("validates viewport reports before parsing and deduping hashes", async () => {
    await expect(setCoreViewport(["not-a-hash"])).rejects.toMatchObject({
      code: "invalid_request",
      details: { field: "info_hash", rule: "invalid" },
    });
    const tooMany = Array.from({ length: 257 }, () => "a".repeat(40));
    await expect(setCoreViewport(tooMany)).rejects.toMatchObject({
      code: "invalid_request",
      details: { field: "info_hashes", rule: "too_many" },
    });
    await expect(
      invoke("core_set_viewport", { infoHashes: ["a".repeat(40), "A".repeat(40)] }),
    ).resolves.toBeNull();
  });

  test("limits stats deltas to the viewport and catches rows up when scrolled in", async () => {
    vi.useFakeTimers();
    const hashA = "1".repeat(40);
    const hashB = "2".repeat(40);
    await addMagnet(hashA, "Alpha");
    await addMagnet(hashB, "Beta");
    const received: EventEnvelope<CoreStreamEvent_Serialize>[] = [];
    const subscription = await subscribeCore((envelope) => {
      received.push(envelope as EventEnvelope<CoreStreamEvent_Serialize>);
    });
    expect(received).toHaveLength(1);
    expect(received[0]?.payload.type).toBe("snapshot");

    // Duplicate and mixed-case entries collapse to the same single-row viewport.
    await setCoreViewport([hashA, hashA, hashA.toUpperCase()]);
    expect(received).toHaveLength(1);
    await vi.advanceTimersByTimeAsync(1000);
    expect(received).toHaveLength(2);
    const firstTick = deltaFrom(received[1] as EventEnvelope<CoreStreamEvent_Serialize>);
    expect(firstTick.removed).toEqual([]);
    expect(firstTick.upserted.map((row) => row.infoHash)).toEqual([hashA]);
    expect(firstTick.upserted[0]?.progressBytes).toBeGreaterThan(0);

    // Scrolling to Beta catches up the statistics updates that were deferred
    // while the row sat outside the viewport.
    await setCoreViewport([hashB]);
    expect(received).toHaveLength(3);
    const caughtUp = deltaFrom(received[2] as EventEnvelope<CoreStreamEvent_Serialize>);
    expect(caughtUp.removed).toEqual([]);
    expect(caughtUp.upserted.map((row) => row.infoHash)).toEqual([hashB]);
    expect(caughtUp.upserted[0]?.progressBytes).toBeGreaterThan(0);

    await vi.advanceTimersByTimeAsync(1000);
    expect(received).toHaveLength(4);
    const secondTick = deltaFrom(received[3] as EventEnvelope<CoreStreamEvent_Serialize>);
    expect(secondTick.upserted.map((row) => row.infoHash)).toEqual([hashB]);

    // Structural changes and removals for hidden rows are still forwarded.
    await pauseTorrent(hashA);
    expect(received).toHaveLength(5);
    const paused = deltaFrom(received[4] as EventEnvelope<CoreStreamEvent_Serialize>);
    expect(paused.upserted.map((row) => row.infoHash)).toEqual([hashA]);
    expect(paused.upserted[0]?.state).toBe("paused");

    await removeTorrent(hashA, false);
    expect(received).toHaveLength(6);
    const removed = deltaFrom(received[5] as EventEnvelope<CoreStreamEvent_Serialize>);
    expect(removed.removed).toEqual([hashA]);
    subscription.close();
  });

  test("chunks large deltas into envelopes within the 64 KiB budget", async () => {
    vi.useFakeTimers();
    const hashes: string[] = [];
    for (let index = 0; index < 40; index += 1) {
      const hash = index.toString(16).padStart(40, "0");
      hashes.push(hash);
      await addMagnet(hash, `Long-${index}-${"x".repeat(2000)}`);
    }
    const received: EventEnvelope<CoreStreamEvent_Serialize>[] = [];
    const subscription = await subscribeCore((envelope) => {
      received.push(envelope as EventEnvelope<CoreStreamEvent_Serialize>);
    });
    expect(received[0]?.payload.type).toBe("snapshot");
    await vi.advanceTimersByTimeAsync(1000);

    const deltas = received.slice(1) as EventEnvelope<CoreStreamEvent_Serialize>[];
    expect(deltas.length).toBeGreaterThan(1);
    const encoder = new TextEncoder();
    const delivered: string[] = [];
    for (const envelope of deltas) {
      expect(encoder.encode(JSON.stringify(envelope)).length).toBeLessThanOrEqual(64 * 1024);
      const delta = deltaFrom(envelope);
      expect(delta.removed).toEqual([]);
      for (const row of delta.upserted) {
        delivered.push(row.infoHash);
      }
    }
    expect(delivered).toEqual(hashes);
    subscription.close();
  });
});
