import { Channel } from "@tauri-apps/api/core";
import { clearMocks, mockIPC } from "@tauri-apps/api/mocks";
import { afterEach, describe, expect, test, vi } from "vitest";

import type {
  EventEnvelope,
  ExternalHandoffDto,
  PlaybackControlDto_Deserialize,
  PlaybackPlaylistEntryDto,
  PlaybackReportDto_Deserialize,
  PlaybackSnapshotDto_Serialize,
  PlaybackStreamEvent,
  SampleRequest,
  SampleResponse,
  SampleStreamEvent,
  SettingsDto_Serialize,
  UpdateSettingsDto,
  UpdateStatusDto_Serialize,
  UpdateStreamEvent_Serialize,
} from "./bindings";
import {
  IPC_PROTOCOL_VERSION,
  cancelUpdate,
  checkForUpdate,
  downloadAndInstallUpdate,
  exitApp,
  formatError,
  getAppPlatform,
  getDynamicColor,
  getMobileStatus,
  getSafeAreaInsets,
  getUpdateStatus,
  playbackClose,
  playbackControl,
  playbackExternal,
  playbackOpen,
  playbackPlaylist,
  playbackReport,
  playbackState,
  playbackSurface,
  requestMobilePermission,
  runSampleRoundtrip,
  setDesktopLabels,
  setDesktopSettings,
  setMobileSettings,
  setUpdateSettings,
  subscribeAndroidBackButton,
  subscribeExternalSources,
  subscribePlayback,
  subscribeUpdate,
  toAppError,
} from "./index";

interface MockInternals {
  runCallback: (id: number, data: unknown) => void;
}

interface RecordedCall {
  cmd: string;
  request: unknown;
  channel: number;
  isChannel: boolean;
}

function internals(): MockInternals {
  const scope = window as unknown as { __TAURI_INTERNALS__?: MockInternals };
  const value = scope.__TAURI_INTERNALS__;
  if (value === undefined || typeof value.runCallback !== "function") {
    throw new Error("Tauri mock IPC is not installed");
  }
  return value;
}

function recordCall(cmd: string, payload: unknown): RecordedCall {
  if (typeof payload !== "object" || payload === null) {
    throw new Error("invoke payload is not an object");
  }
  const { onEvent, request } = payload as Record<string, unknown>;
  if (typeof onEvent !== "object" || onEvent === null || !("id" in onEvent)) {
    throw new Error("onEvent is not a Channel");
  }
  const id = onEvent.id;
  if (typeof id !== "number") {
    throw new Error("onEvent channel id is missing");
  }
  return { cmd, request, channel: id, isChannel: onEvent instanceof Channel };
}

function deliver(channel: number, index: number, message: unknown): void {
  internals().runCallback(channel, { index, message });
}

function snapshotEnvelope(
  seq: number,
  label: string,
  counter: number,
  protocolVersion = IPC_PROTOCOL_VERSION,
): EventEnvelope<SampleStreamEvent> {
  return {
    protocolVersion,
    seq,
    emittedAtMs: 1_798_425_600_000,
    payload: { type: "snapshot", snapshot: { label, counter } },
  };
}

function deltaEnvelope(seq: number, counterDelta: number): EventEnvelope<SampleStreamEvent> {
  return {
    protocolVersion: IPC_PROTOCOL_VERSION,
    seq,
    emittedAtMs: 1_798_425_600_000,
    payload: { type: "delta", delta: { counterDelta } },
  };
}

function sampleResponse(increment: number): SampleResponse {
  return { label: "swarm", counter: increment, snapshotSeq: 1, deltaSeq: 2 };
}

afterEach(() => {
  clearMocks();
});

describe("generated sample command round-trip", () => {
  test("streams snapshot then delta through a typed channel", async () => {
    const calls: RecordedCall[] = [];
    mockIPC((cmd, payload) => {
      if (cmd !== "ipc_sample_roundtrip") {
        throw new Error(`unexpected command ${cmd}`);
      }
      const call = recordCall(cmd, payload);
      calls.push(call);
      deliver(call.channel, 0, snapshotEnvelope(1, "swarm", 0));
      deliver(call.channel, 1, deltaEnvelope(2, 7));
      return sampleResponse(7);
    });

    const request: SampleRequest = { label: "swarm", increment: 7 };
    const run = await runSampleRoundtrip(request);

    expect(calls).toHaveLength(1);
    const call = calls[0];
    expect(call?.cmd).toBe("ipc_sample_roundtrip");
    expect(call?.request).toEqual(request);
    expect(call?.isChannel).toBe(true);
    expect(run.attempts).toBe(1);
    expect(run.events).toBe(2);
    expect(run.rejection).toBeNull();
    expect(run.projection).toEqual({ status: "current", label: "swarm", counter: 7, lastSeq: 2 });
    expect(run.response).toEqual({ label: "swarm", counter: 7, snapshotSeq: 1, deltaSeq: 2 });
  });

  test("normalizes a typed error envelope and localizes its message key", async () => {
    const envelope = {
      code: "invalid_request",
      message_key: "error.ipc.invalid_request",
      details: { field: "increment", rule: "out_of_range" },
    };
    mockIPC((cmd) => {
      if (cmd === "ipc_sample_roundtrip") {
        throw envelope;
      }
      throw new Error(`unexpected command ${cmd}`);
    });

    await expect(runSampleRoundtrip({ label: "swarm", increment: 0 })).rejects.toEqual(envelope);
    expect(formatError(envelope)).toBe("The request was not valid.");
  });

  test("requests a fresh snapshot when the first stream has a gap", async () => {
    let attempts = 0;
    mockIPC((cmd, payload) => {
      if (cmd !== "ipc_sample_roundtrip") {
        throw new Error(`unexpected command ${cmd}`);
      }
      attempts += 1;
      const call = recordCall(cmd, payload);
      if (attempts === 1) {
        deliver(call.channel, 0, snapshotEnvelope(1, "swarm", 0));
        deliver(call.channel, 1, deltaEnvelope(3, 7));
      } else {
        deliver(call.channel, 0, snapshotEnvelope(1, "swarm", 0));
        deliver(call.channel, 1, deltaEnvelope(2, 7));
      }
      return sampleResponse(7);
    });

    const run = await runSampleRoundtrip({ label: "swarm", increment: 7 });

    expect(attempts).toBe(2);
    expect(run.attempts).toBe(2);
    expect(run.events).toBe(2);
    expect(run.rejection).toBeNull();
    expect(run.projection).toEqual({ status: "current", label: "swarm", counter: 7, lastSeq: 2 });
  });

  test("surfaces staleness when the resubscribe also fails", async () => {
    mockIPC((cmd, payload) => {
      if (cmd !== "ipc_sample_roundtrip") {
        throw new Error(`unexpected command ${cmd}`);
      }
      const call = recordCall(cmd, payload);
      deliver(call.channel, 0, snapshotEnvelope(1, "swarm", 0));
      deliver(call.channel, 1, deltaEnvelope(5, 7));
      return sampleResponse(7);
    });

    const run = await runSampleRoundtrip({ label: "swarm", increment: 7 });

    expect(run.attempts).toBe(2);
    expect(run.rejection).toBe("sequence_gap");
    expect(run.projection).toEqual({ status: "stale", label: "swarm", counter: 0, lastSeq: 1 });
  });
});

describe("playback IPC wrappers", () => {
  test("subscribes with a typed channel and stops forwarding after close", async () => {
    const snapshot = {
      infoHash: "a".repeat(40),
      fileIndex: 0,
    } as unknown as PlaybackSnapshotDto_Serialize;
    const envelope = (
      seq: number,
      payload: PlaybackStreamEvent,
    ): EventEnvelope<PlaybackStreamEvent> => ({
      protocolVersion: IPC_PROTOCOL_VERSION,
      seq,
      emittedAtMs: 1_798_425_600_000,
      payload,
    });
    let channelId = -1;
    mockIPC((cmd, payload) => {
      if (cmd !== "playback_subscribe") {
        throw new Error(`unexpected command ${cmd}`);
      }
      if (typeof payload !== "object" || payload === null) {
        throw new Error("invoke payload is not an object");
      }
      const { onEvent } = payload as Record<string, unknown>;
      if (!(onEvent instanceof Channel)) {
        throw new Error("onEvent is not a Channel");
      }
      channelId = onEvent.id;
      deliver(channelId, 0, envelope(1, { type: "snapshot", snapshot }));
      return snapshot;
    });

    const received: unknown[] = [];
    const subscription = await subscribePlayback((value) => received.push(value));
    expect(subscription.snapshot).toBe(snapshot);
    expect(received).toHaveLength(1);

    deliver(channelId, 1, envelope(2, { type: "changed", snapshot: null, atMs: 1 }));
    expect(received).toHaveLength(2);
    subscription.close();
    deliver(channelId, 2, envelope(3, { type: "changed", snapshot: null, atMs: 2 }));
    expect(received).toHaveLength(2);
  });

  test("forwards playback arguments and normalizes results and rejections", async () => {
    const hash = "a".repeat(40);
    const snapshot = {
      infoHash: hash,
      fileIndex: 2,
    } as unknown as PlaybackSnapshotDto_Serialize;
    const handoff: ExternalHandoffDto = {
      infoHash: hash,
      fileIndex: 2,
      title: "Episode 2.mp4",
      targetKind: "local_file",
    };
    const entries: PlaybackPlaylistEntryDto[] = [];
    const control: PlaybackControlDto_Deserialize = { type: "seek", positionMs: 5_000 };
    const report: PlaybackReportDto_Deserialize = {
      infoHash: hash,
      fileIndex: 2,
      seekGeneration: 0,
      status: "playing",
      positionMs: 5_000,
      durationMs: 60_000,
      tracks: [],
      error: null,
    };
    const calls: Array<{ cmd: string; payload: unknown }> = [];
    mockIPC((cmd, payload) => {
      calls.push({ cmd, payload });
      switch (cmd) {
        case "playback_playlist":
          return entries;
        case "playback_open":
        case "playback_control":
        case "playback_report":
        case "playback_state":
          return snapshot;
        case "playback_close":
        case "playback_surface":
          return null;
        case "playback_external":
          return handoff;
        default:
          throw new Error(`unexpected command ${cmd}`);
      }
    });

    await expect(playbackPlaylist(hash)).resolves.toEqual(entries);
    await expect(playbackOpen(hash, 2, true)).resolves.toBe(snapshot);
    await expect(playbackClose()).resolves.toBeUndefined();
    await expect(playbackControl(control)).resolves.toBe(snapshot);
    await expect(playbackReport(report)).resolves.toBe(snapshot);
    await expect(playbackState()).resolves.toBe(snapshot);
    await expect(playbackExternal(hash, 2, "local_file")).resolves.toEqual(handoff);
    const rect = { left: 12.5, top: 40, width: 640, height: 360 };
    await expect(playbackSurface(rect)).resolves.toBeUndefined();
    await expect(playbackSurface(null)).resolves.toBeUndefined();

    expect(calls.find((call) => call.cmd === "playback_playlist")?.payload).toEqual({
      infoHash: hash,
    });
    expect(calls.find((call) => call.cmd === "playback_open")?.payload).toEqual({
      infoHash: hash,
      fileIndex: 2,
      autoplay: true,
    });
    expect(calls.find((call) => call.cmd === "playback_close")).toBeDefined();
    expect(calls.find((call) => call.cmd === "playback_control")?.payload).toEqual({ control });
    expect(calls.find((call) => call.cmd === "playback_report")?.payload).toEqual({ report });
    expect(calls.find((call) => call.cmd === "playback_state")).toBeDefined();
    expect(calls.find((call) => call.cmd === "playback_external")?.payload).toEqual({
      infoHash: hash,
      fileIndex: 2,
      source: "local_file",
    });
    expect(
      calls.filter((call) => call.cmd === "playback_surface").map((call) => call.payload),
    ).toEqual([{ rect }, { rect: null }]);

    mockIPC((cmd) => {
      if (cmd === "playback_report" || cmd === "playback_state") {
        return null;
      }
      throw new Error(`unexpected command ${cmd}`);
    });
    await expect(playbackReport(report)).resolves.toBeNull();
    await expect(playbackState()).resolves.toBeNull();

    const typedError = {
      code: "playback_not_active",
      message_key: "error.playback.not_active",
      details: {},
    };
    mockIPC(() => {
      throw typedError;
    });
    await expect(playbackControl(control)).rejects.toEqual(typedError);
    await expect(playbackExternal(hash, 2, "stream")).rejects.toEqual(typedError);

    mockIPC(() => {
      throw new Error("transport down");
    });
    await expect(playbackOpen(hash, 2, false)).rejects.toEqual({
      code: "ipc_unavailable",
      message_key: "error.ipc.unavailable",
      details: {},
    });
  });
});

describe("desktop IPC wrappers", () => {
  test("subscribes to the external-source channel and stops forwarding after close", async () => {
    let channelId = -1;
    mockIPC((cmd, payload) => {
      if (cmd !== "external_sources_subscribe") {
        throw new Error(`unexpected command ${cmd}`);
      }
      if (typeof payload !== "object" || payload === null) {
        throw new Error("invoke payload is not an object");
      }
      const { onEvent } = payload as Record<string, unknown>;
      if (!(onEvent instanceof Channel)) {
        throw new Error("onEvent is not a Channel");
      }
      channelId = onEvent.id;
      deliver(channelId, 0, {
        protocolVersion: IPC_PROTOCOL_VERSION,
        seq: 1,
        emittedAtMs: 1_798_425_600_000,
        payload: { type: "snapshot", pending: [] },
      });
      return null;
    });

    const received: unknown[] = [];
    const subscription = await subscribeExternalSources((envelope) => received.push(envelope));
    expect(received).toHaveLength(1);

    deliver(channelId, 1, {
      protocolVersion: IPC_PROTOCOL_VERSION,
      seq: 2,
      emittedAtMs: 1_798_425_600_001,
      payload: {
        type: "source",
        source: {
          kind: "magnet",
          text: "magnet:?xt=urn%3Abtih%3A" + "a".repeat(40),
          fileName: null,
          fileBytes: null,
        },
      },
    });
    expect(received).toHaveLength(2);

    subscription.close();
    deliver(channelId, 2, {
      protocolVersion: IPC_PROTOCOL_VERSION,
      seq: 3,
      emittedAtMs: 1_798_425_600_002,
      payload: { type: "snapshot", pending: [] },
    });
    expect(received).toHaveLength(2);
  });

  test("forwards desktop settings, platform, and shell-label commands", async () => {
    const settings = {
      desktop: { startOnLogin: true, hideToTrayOnClose: false },
      update: { enabled: false, channel: "stable" },
    } as unknown as SettingsDto_Serialize;
    const calls: Array<{ cmd: string; payload: unknown }> = [];
    mockIPC((cmd, payload) => {
      calls.push({ cmd, payload });
      switch (cmd) {
        case "settings_set_desktop":
          return settings;
        case "app_platform":
          return "desktop";
        case "desktop_set_labels":
          return null;
        default:
          throw new Error(`unexpected command ${cmd}`);
      }
    });

    const desktop = { startOnLogin: true, hideToTrayOnClose: false };
    await expect(setDesktopSettings(desktop)).resolves.toBe(settings);
    await expect(getAppPlatform()).resolves.toBe("desktop");
    const labels = {
      trayTooltip: "Swarm",
      trayShow: "Show Swarm",
      trayQuit: "Quit Swarm",
      notificationTitle: "Download complete",
      notificationBody: "{name} finished downloading.",
    };
    await expect(setDesktopLabels(labels)).resolves.toBeUndefined();

    expect(calls).toHaveLength(3);
    expect(calls[0]).toEqual({ cmd: "settings_set_desktop", payload: { desktop } });
    expect(calls[1]?.cmd).toBe("app_platform");
    expect(calls[2]).toEqual({ cmd: "desktop_set_labels", payload: { labels } });
  });

  test("forwards mobile settings, status, and permission commands", async () => {
    const settings = {
      mobile: { wifiOnly: true, batteryAware: false },
    } as unknown as SettingsDto_Serialize;
    const status = { supported: false } as unknown as Record<string, unknown>;
    const insets = { top: 24, right: 0, bottom: 16, left: 0 };
    const dynamicColor = { available: false, light: null, dark: null };
    const calls: Array<{ cmd: string; payload: unknown }> = [];
    mockIPC((cmd, payload) => {
      calls.push({ cmd, payload });
      switch (cmd) {
        case "settings_set_mobile":
          return settings;
        case "mobile_status":
          return status;
        case "mobile_request_permission":
          return status;
        case "mobile_safe_area_insets":
          return insets;
        case "mobile_dynamic_color":
          return dynamicColor;
        default:
          throw new Error(`unexpected command ${cmd}`);
      }
    });

    const mobile = { wifiOnly: true, batteryAware: false };
    await expect(setMobileSettings(mobile)).resolves.toBe(settings);
    await expect(getMobileStatus()).resolves.toBe(status);
    await expect(requestMobilePermission("local_network")).resolves.toBe(status);
    await expect(getSafeAreaInsets()).resolves.toBe(insets);
    await expect(getDynamicColor()).resolves.toBe(dynamicColor);

    expect(calls).toHaveLength(5);
    expect(calls[0]).toEqual({ cmd: "settings_set_mobile", payload: { mobile } });
    expect(calls[1]?.cmd).toBe("mobile_status");
    expect(calls[2]).toEqual({
      cmd: "mobile_request_permission",
      payload: { permission: "local_network" },
    });
    expect(calls[3]?.cmd).toBe("mobile_safe_area_insets");
    expect(calls[4]?.cmd).toBe("mobile_dynamic_color");
  });

  test("subscribes to Android back presses and exits through the app plugin", async () => {
    const calls: Array<{ cmd: string; payload: Record<string, unknown> }> = [];
    let channelId = -1;
    mockIPC((cmd, payload) => {
      const body = (payload ?? {}) as Record<string, unknown>;
      calls.push({ cmd, payload: body });
      switch (cmd) {
        case "plugin:app|register_listener": {
          if (!(body["handler"] instanceof Channel)) {
            throw new Error("handler is not a Channel");
          }
          channelId = body["handler"].id;
          return null;
        }
        case "plugin:app|remove_listener":
        case "plugin:app|exit":
          return null;
        default:
          throw new Error(`unexpected command ${cmd}`);
      }
    });

    const onBack = vi.fn();
    const unregister = await subscribeAndroidBackButton(onBack);
    expect(calls).toHaveLength(1);
    expect(calls[0]?.cmd).toBe("plugin:app|register_listener");
    expect(calls[0]?.payload["event"]).toBe("back-button");

    deliver(channelId, 0, { canGoBack: false });
    expect(onBack).toHaveBeenCalledTimes(1);

    await unregister();
    expect(calls[1]).toEqual({
      cmd: "plugin:app|remove_listener",
      payload: { event: "back-button", channelId },
    });

    await expect(exitApp()).resolves.toBeUndefined();
    expect(calls[2]).toEqual({ cmd: "plugin:app|exit", payload: { code: 0 } });
  });

  test("subscribes to the update stream and forwards update commands", async () => {
    const idle = {
      phase: "idle",
      currentVersion: "0.1.0",
      availableVersion: null,
      releaseNotes: null,
      releaseDate: null,
      downloadedBytes: 0,
      totalBytes: null,
      error: null,
    } as UpdateStatusDto_Serialize;
    const available = {
      ...idle,
      phase: "available",
      availableVersion: "0.2.0",
    } as UpdateStatusDto_Serialize;
    const settings = {
      update: { enabled: true, channel: "beta" },
    } as unknown as SettingsDto_Serialize;
    let channelId = -1;
    const calls: Array<{ cmd: string; payload: unknown }> = [];
    mockIPC((cmd, payload) => {
      calls.push({ cmd, payload });
      switch (cmd) {
        case "update_subscribe": {
          if (typeof payload !== "object" || payload === null) {
            throw new Error("invoke payload is not an object");
          }
          const { onEvent } = payload as Record<string, unknown>;
          if (!(onEvent instanceof Channel)) {
            throw new Error("onEvent is not a Channel");
          }
          channelId = onEvent.id;
          deliver(channelId, 0, {
            protocolVersion: IPC_PROTOCOL_VERSION,
            seq: 1,
            emittedAtMs: 1_798_425_600_000,
            payload: { type: "snapshot", status: idle },
          });
          return idle;
        }
        case "settings_set_update":
          return settings;
        case "update_status":
          return idle;
        case "update_check":
          return available;
        case "update_download_and_install":
          return { ...available, phase: "downloading" };
        case "update_cancel":
          return idle;
        default:
          throw new Error(`unexpected command ${cmd}`);
      }
    });

    const received: unknown[] = [];
    const subscription = await subscribeUpdate((envelope) => received.push(envelope));
    expect(subscription.snapshot).toBe(idle);
    expect(received).toHaveLength(1);

    const next: EventEnvelope<UpdateStreamEvent_Serialize> = {
      protocolVersion: IPC_PROTOCOL_VERSION,
      seq: 2,
      emittedAtMs: 1_798_425_600_001,
      payload: { type: "status", status: available },
    };
    deliver(channelId, 1, next);
    expect(received).toHaveLength(2);

    subscription.close();
    deliver(channelId, 2, {
      protocolVersion: IPC_PROTOCOL_VERSION,
      seq: 3,
      emittedAtMs: 1_798_425_600_002,
      payload: { type: "status", status: idle },
    });
    expect(received).toHaveLength(2);

    const update: UpdateSettingsDto = { enabled: true, channel: "beta" };
    await expect(setUpdateSettings(update)).resolves.toBe(settings);
    await expect(getUpdateStatus()).resolves.toBe(idle);
    await expect(checkForUpdate()).resolves.toBe(available);
    await expect(downloadAndInstallUpdate()).resolves.toMatchObject({ phase: "downloading" });
    await expect(cancelUpdate()).resolves.toBe(idle);

    expect(calls.find((call) => call.cmd === "settings_set_update")?.payload).toEqual({ update });
    expect(calls.find((call) => call.cmd === "update_status")).toBeDefined();
    expect(calls.find((call) => call.cmd === "update_check")).toBeDefined();
    expect(calls.find((call) => call.cmd === "update_download_and_install")).toBeDefined();
    expect(calls.find((call) => call.cmd === "update_cancel")).toBeDefined();

    const typedError = {
      code: "update_unconfigured",
      message_key: "error.update.unconfigured",
      details: { rule: "unconfigured" },
    };
    mockIPC(() => {
      throw typedError;
    });
    await expect(checkForUpdate()).rejects.toEqual(typedError);
    await expect(downloadAndInstallUpdate()).rejects.toEqual(typedError);
    await expect(cancelUpdate()).rejects.toEqual(typedError);
    await expect(getUpdateStatus()).rejects.toEqual(typedError);

    mockIPC(() => {
      throw new Error("transport down");
    });
    await expect(subscribeUpdate(() => undefined)).rejects.toEqual({
      code: "ipc_unavailable",
      message_key: "error.ipc.unavailable",
      details: {},
    });
  });
});

describe("error envelope normalization", () => {
  test("turns framework rejections into ipc_unavailable", async () => {
    mockIPC(() => {
      throw new Error("window.__TAURI_INTERNALS__ is undefined");
    });

    await expect(runSampleRoundtrip({ label: "swarm", increment: 7 })).rejects.toEqual({
      code: "ipc_unavailable",
      message_key: "error.ipc.unavailable",
      details: {},
    });
    expect(formatError(new Error("boom"))).toBe(
      "The app shell is not reachable. Restart Swarm and try again.",
    );
  });

  test("falls back to the internal message for unknown keys", () => {
    const unknown = { code: "future_code", message_key: "error.future.unknown", details: {} };
    expect(formatError(unknown)).toBe("Something went wrong inside the app.");
  });

  test("rejects envelopes with non-string details", () => {
    const malformed = {
      code: "invalid_request",
      message_key: "error.ipc.invalid_request",
      details: 7,
    };
    expect(toAppError(malformed)).toEqual({
      code: "ipc_unavailable",
      message_key: "error.ipc.unavailable",
      details: {},
    });
  });

  test("copies a valid envelope without extra fields", () => {
    const envelope = {
      code: "invalid_request",
      message_key: "error.ipc.invalid_request",
      details: { field: "increment", rule: "out_of_range" },
      extra: true,
    };
    expect(toAppError(envelope)).toEqual({
      code: "invalid_request",
      message_key: "error.ipc.invalid_request",
      details: { field: "increment", rule: "out_of_range" },
    });
  });
});
