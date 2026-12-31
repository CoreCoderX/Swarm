// The only module that talks to the Tauri shell (AGENTS.md §4).
//
// Command names, argument names, and DTOs come from the generated
// `bindings.ts` (ADR-0007). This module adds error normalization and the
// snapshot + delta stream rules; it adds no hand-written wire types.

import { exit, onBackButtonPress } from "@tauri-apps/api/app";
import { Channel, isTauri } from "@tauri-apps/api/core";

import {
  commands,
  type AddTorrentRequestDto_Deserialize,
  type AdvancedSettingsDto,
  type AppPlatformDto,
  type CompletionActionsDto_Deserialize,
  type ConnectionInfoDto_Serialize,
  type CoreSnapshotDto,
  type CoreStreamEvent_Serialize,
  type CreateTorrentRequestDto_Deserialize,
  type CreatedTorrentDto,
  type DesktopSettingsDto,
  type DynamicColorDto_Serialize,
  type EventEnvelope,
  type ExternalHandoffDto,
  type ExternalSourceEvent_Serialize,
  type GlobalStatsDto,
  type LabelDto,
  type MobilePermissionDto,
  type MobileSettingsDto_Deserialize,
  type MobileStatusDto_Serialize,
  type NetworkSettingsDto_Deserialize,
  type PathsSettingsDto_Deserialize,
  type PeerDto_Serialize,
  type PieceMapDto,
  type PlaybackControlDto_Deserialize,
  type PlaybackPlaylistEntryDto,
  type PlaybackReportDto_Deserialize,
  type PlaybackSnapshotDto_Serialize,
  type PlaybackStreamEvent_Serialize,
  type PlaybackSurfaceRectDto,
  type PreviewRequest_Deserialize,
  type QueueLimitsDto,
  type SafeAreaInsetsDto_Serialize,
  type SampleRequest,
  type SearchProviderInfoDto_Serialize,
  type SearchRequestDto,
  type SearchResponseDto_Serialize,
  type SearchSettingsDto_Deserialize,
  type SampleResponse,
  type SampleStreamEvent,
  type SeedGoalDto_Deserialize,
  type SettingsDto,
  type ShellLabelsDto,
  type SpeedPointDto,
  type SpeedSettingsDto,
  type ThirdPartyNoticesDto,
  type TorrentDetailsDto_Serialize,
  type TorrentDto_Serialize,
  type TorrentPreviewDto,
  type UiSettingsDto,
  type UpdateSettingsDto,
  type UpdateStatusDto_Serialize,
  type UpdateStreamEvent_Serialize,
  type WatchSettingsDto_Deserialize,
} from "./bindings";
import { toAppError } from "./errors";
import {
  EMPTY_SAMPLE_PROJECTION,
  applySampleEnvelope,
  type SampleProjection,
  type StreamRejection,
} from "./projection";

export { IPC_PROTOCOL_VERSION } from "./bindings";
export type {
  AddTorrentRequestDto_Deserialize,
  AdvancedSettingsDto,
  AppError,
  AppPlatformDto,
  CompletionActionsDto_Deserialize,
  ConnectionInfoDto,
  ConnectionInfoDto_Serialize,
  CoreDeltaDto_Serialize,
  CoreSnapshotDto,
  CoreStreamEvent,
  CoreStreamEvent_Serialize,
  CreateTorrentRequestDto_Deserialize,
  CreatedTorrentDto,
  DegradedIndexerDto,
  DegradedIndexerDto_Serialize,
  DesktopSettingsDto,
  DynamicColorDto_Serialize,
  EventEnvelope,
  ExternalHandoffDto,
  ExternalSourceDto_Serialize,
  ExternalSourceEvent_Serialize,
  GlobalStatsDto,
  LabelDto,
  MobileBatteryDto,
  MobileBatteryDto_Serialize,
  MobileBlockerDto,
  MobileForegroundDto,
  MobileNetworkDto,
  MobilePermissionDto,
  MobilePermissionStateDto,
  MobilePermissionsDto,
  MobileSettingsDto,
  MobileSettingsDto_Deserialize,
  MobileSettingsDto_Serialize,
  MobileStatusDto,
  MobileStatusDto_Deserialize,
  MobileStatusDto_Serialize,
  MobileStorageDto,
  MobileStorageDto_Serialize,
  MobileTransportDto,
  NetworkSettingsDto_Deserialize,
  PathsSettingsDto_Deserialize,
  PeerDto,
  PeerDto_Serialize,
  PieceMapDto,
  PlaybackAvailabilityDto,
  PlaybackControlDto_Deserialize,
  PlaybackErrorDto,
  PlaybackPlaylistEntryDto,
  PlaybackProgressDto,
  PlaybackReportDto_Deserialize,
  PlaybackSnapshotDto_Serialize,
  PlaybackStreamEvent_Serialize,
  PlaybackSubtitleDto_Serialize,
  PlaybackSurfaceRectDto,
  PlaybackTrackDto_Deserialize,
  PlaybackTrackDto_Serialize,
  PreviewRequest_Deserialize,
  QueueLimitsDto,
  SafeAreaInsetsDto_Serialize,
  SampleRequest,
  SampleResponse,
  SampleStreamEvent,
  SearchProviderCapabilitiesDto,
  SearchProviderInfoDto,
  SearchProviderInfoDto_Serialize,
  SearchProviderStatusDto,
  SearchProviderStatusDto_Serialize,
  SearchRequestDto,
  SearchResponseDto,
  SearchResponseDto_Serialize,
  SearchResultDto,
  SearchResultDto_Serialize,
  SearchSettingsDto,
  SearchSettingsDto_Deserialize,
  SearchSettingsDto_Serialize,
  SeedGoalDto,
  SeedGoalDto_Deserialize,
  SeedGoalDto_Serialize,
  SettingsDto,
  ShellLabelsDto,
  SpeedLimitsDto,
  SpeedPointDto,
  SpeedScheduleDto,
  SpeedSettingsDto,
  ThirdPartyNoticesDto,
  TorrentDetailsDto,
  TorrentDetailsDto_Serialize,
  TorrentDto,
  TorrentDto_Deserialize,
  TorrentDto_Serialize,
  TorrentFileDto,
  TorrentPreviewDto,
  TrackerStatusDto,
  TrackerStatusDto_Serialize,
  UiSettingsDto,
  UpdateChannelDto,
  UpdatePhaseDto,
  UpdateSettingsDto,
  UpdateStatusDto,
  UpdateStatusDto_Deserialize,
  UpdateStatusDto_Serialize,
  UpdateStreamEvent,
  UpdateStreamEvent_Deserialize,
  UpdateStreamEvent_Serialize,
  WatchSettingsDto,
  WatchSettingsDto_Deserialize,
  WebSeedDto,
} from "./bindings";
export {
  IPC_UNAVAILABLE_CODE,
  IPC_UNAVAILABLE_MESSAGE_KEY,
  INTERNAL_MESSAGE_KEY,
  describeError,
  errorMessageKey,
  errorTargetsField,
  formatError,
  toAppError,
} from "./errors";
export {
  EMPTY_EXTERNAL_SOURCE_PROJECTION,
  applyExternalSourceEnvelope,
  resetExternalSourceStream,
} from "./externalSourceProjection";
export type {
  ExternalSourceEnvelopeResult,
  ExternalSourceProjection,
} from "./externalSourceProjection";
export { EMPTY_SAMPLE_PROJECTION, applySampleEnvelope } from "./projection";
export type { ProjectionStatus, SampleProjection, StreamRejection } from "./projection";
export {
  EMPTY_TORRENT_PROJECTION,
  applyTorrentEnvelope,
  resetTorrentStream,
} from "./torrentProjection";
export type { TorrentEnvelopeResult, TorrentProjection } from "./torrentProjection";
export {
  EMPTY_UPDATE_PROJECTION,
  applyUpdateEnvelope,
  resetUpdateStream,
} from "./updateProjection";
export type { UpdateEnvelopeResult, UpdateProjection } from "./updateProjection";

/** Transport the UI is currently talking to. */
export type IpcRuntime = "tauri" | "mock" | "unavailable";

let activeRuntime: IpcRuntime | null = null;
let initializing: Promise<IpcRuntime> | null = null;

/** Decides which IPC transport a process should use. */
export function selectIpcRuntime(inTauri: boolean, allowMock: boolean): IpcRuntime {
  if (inTauri) {
    return "tauri";
  }
  return allowMock ? "mock" : "unavailable";
}

async function resolveRuntime(): Promise<IpcRuntime> {
  if (isTauri()) {
    return selectIpcRuntime(true, false);
  }
  // The mock import stays inside this compile-time condition. Production
  // builds fold the condition to `false`, so the mock module and its chunk
  // are never emitted (`scripts/check-production-bundle.mjs` verifies it).
  if (import.meta.env.DEV || import.meta.env.MODE === "mock") {
    const { installMockIpc } = await import("./mock.ts");
    installMockIpc();
    return selectIpcRuntime(false, true);
  }
  return selectIpcRuntime(false, false);
}

/**
 * Resolves the IPC transport once before the UI mounts.
 *
 * Inside Tauri (`window.isTauri`) the generated bindings call the real shell.
 * In a plain browser, dev builds and `--mode mock` builds install the dynamic
 * mock import; production builds take the `unavailable` branch and the
 * bundler drops the mock chunk entirely.
 */
export function initIpc(): Promise<IpcRuntime> {
  if (activeRuntime !== null) {
    return Promise.resolve(activeRuntime);
  }
  if (initializing !== null) {
    return initializing;
  }
  initializing = resolveRuntime()
    .then((runtime) => {
      activeRuntime = runtime;
      return runtime;
    })
    .catch((error: unknown) => {
      initializing = null;
      throw error;
    });
  return initializing;
}

/** Returns the transport resolved by {@link initIpc} (`unavailable` before init). */
export function getIpcRuntime(): IpcRuntime {
  return activeRuntime ?? "unavailable";
}

async function normalized<T>(call: () => Promise<T>): Promise<T> {
  try {
    return await call();
  } catch (error) {
    throw toAppError(error);
  }
}

/** Outcome of one {@link runSampleRoundtrip} call. */
export interface SampleRun {
  /** Typed command response returned by Rust. */
  response: SampleResponse;
  /** Number of channel envelopes received in the final attempt. */
  events: number;
  /** 1 after a clean run, 2 when a fresh snapshot was requested. */
  attempts: number;
  /** Projection rebuilt from the final attempt's envelopes. */
  projection: SampleProjection;
  /** Last rejected envelope in the final attempt, or `null` when all applied. */
  rejection: StreamRejection | null;
}

async function runSampleOnce(request: SampleRequest): Promise<SampleRun> {
  const received: EventEnvelope<SampleStreamEvent>[] = [];
  const channel = new Channel<EventEnvelope<SampleStreamEvent>>();
  channel.onmessage = (envelope) => {
    received.push(envelope);
  };
  const response = await normalized(() => commands.ipcSampleRoundtrip(request, channel));
  let projection = EMPTY_SAMPLE_PROJECTION;
  let rejection: StreamRejection | null = null;
  for (const envelope of received) {
    const result = applySampleEnvelope(projection, envelope);
    projection = result.state;
    if (!result.accepted) {
      rejection = result.reason;
    }
  }
  return { response, events: received.length, attempts: 1, projection, rejection };
}

/**
 * Runs the sample command and projects its stream.
 *
 * If the first attempt does not end with a `current` projection (a rejected
 * envelope, a gap, or no snapshot), the command is invoked once more on a new
 * channel. A new channel restarts at seq 1, so the new snapshot replaces the
 * stale projection. The second attempt's result is returned with `attempts: 2`,
 * leaving any remaining staleness visible to the caller.
 */
export async function runSampleRoundtrip(request: SampleRequest): Promise<SampleRun> {
  const first = await runSampleOnce(request);
  if (first.projection.status === "current") {
    return first;
  }
  const second = await runSampleOnce(request);
  return { ...second, attempts: 2 };
}

/** Returns aggregate session statistics and recent speed history. */
export function getGlobalStats(): Promise<GlobalStatsDto> {
  return normalized(() => commands.coreStats());
}

/** Snapshot returned by {@link subscribeCore} alongside the live channel. */
export interface CoreSubscription {
  /** Initial list snapshot also delivered on the channel at sequence 1. */
  snapshot: CoreSnapshotDto;
  /** Stops forwarding further envelopes to the handler. */
  close(): void;
}

/**
 * Opens a core list stream: delivers the initial snapshot at seq 1 on the
 * channel and forwards coalesced deltas until {@link CoreSubscription.close}
 * is called. Every envelope must be fed into `applyTorrentEnvelope`.
 */
export async function subscribeCore(
  onEnvelope: (envelope: unknown) => void,
): Promise<CoreSubscription> {
  const channel = new Channel<EventEnvelope<CoreStreamEvent_Serialize>>();
  let closed = false;
  channel.onmessage = (envelope) => {
    if (!closed) {
      onEnvelope(envelope);
    }
  };
  const snapshot = await normalized(() => commands.coreSubscribe(channel));
  return {
    snapshot,
    close: () => {
      closed = true;
    },
  };
}

/**
 * Reports which torrent rows the UI is rendering, plus any open overlay rows,
 * so the shell limits statistics updates to visible entries.
 */
export function setCoreViewport(infoHashes: readonly string[]): Promise<void> {
  return normalized(() => commands.coreSetViewport([...infoHashes])).then(() => undefined);
}

/** Lists every managed torrent in queue order. */
export function listTorrents(): Promise<TorrentDto_Serialize[]> {
  return normalized(() => commands.torrentList());
}

/** Returns one managed torrent. */
export function getTorrent(infoHash: string): Promise<TorrentDto_Serialize> {
  return normalized(() => commands.torrentGet(infoHash));
}

/** Previews a torrent source without adding it. */
export function previewTorrent(request: PreviewRequest_Deserialize): Promise<TorrentPreviewDto> {
  return normalized(() => commands.torrentPreview(request));
}

/** Adds a torrent and returns its list row. */
export function addTorrent(
  request: AddTorrentRequestDto_Deserialize,
): Promise<TorrentDto_Serialize> {
  return normalized(() => commands.torrentAdd(request));
}

/** Pauses a torrent. */
export function pauseTorrent(infoHash: string): Promise<TorrentDto_Serialize> {
  return normalized(() => commands.torrentPause(infoHash));
}

/** Resumes a torrent under queue rules. */
export function resumeTorrent(infoHash: string): Promise<TorrentDto_Serialize> {
  return normalized(() => commands.torrentResume(infoHash));
}

/** Force-starts a torrent, bypassing active-slot limits. */
export function forceStartTorrent(infoHash: string): Promise<TorrentDto_Serialize> {
  return normalized(() => commands.torrentForceStart(infoHash));
}

/** Re-checks a torrent's files on disk. */
export function forceRecheckTorrent(infoHash: string): Promise<TorrentDto_Serialize> {
  return normalized(() => commands.torrentForceRecheck(infoHash));
}

/** Removes a torrent, optionally deleting its downloaded files. */
export function removeTorrent(infoHash: string, deleteFiles: boolean): Promise<void> {
  return normalized(() => commands.torrentRemove(infoHash, deleteFiles)).then(() => undefined);
}

/** Replaces the selected file set (`null` selects every file). */
export function setFileSelection(
  infoHash: string,
  files: number[] | null,
): Promise<TorrentDto_Serialize> {
  return normalized(() => commands.torrentSetFileSelection(infoHash, files));
}

/** Replaces the per-file priority tiers (`skip`, `low`, `normal`, `high`). */
export function setFilePriorities(
  infoHash: string,
  priorities: readonly string[],
): Promise<TorrentDto_Serialize> {
  return normalized(() => commands.torrentSetFilePriorities(infoHash, [...priorities]));
}

/** Returns files, trackers, peers, piece map, and speed history for a torrent. */
export function getTorrentDetails(infoHash: string): Promise<TorrentDetailsDto_Serialize> {
  return normalized(() => commands.torrentDetails(infoHash));
}

/** Returns live peers for a torrent. */
export function getTorrentPeers(infoHash: string): Promise<PeerDto_Serialize[]> {
  return normalized(() => commands.torrentPeers(infoHash));
}

/** Returns the tracker list for a torrent. */
export function getTorrentTrackers(infoHash: string): Promise<string[]> {
  return normalized(() => commands.torrentTrackers(infoHash));
}

/** Replaces the tracker list for a torrent. */
export function setTorrentTrackers(
  infoHash: string,
  trackers: string[],
): Promise<TorrentDto_Serialize> {
  return normalized(() => commands.torrentSetTrackers(infoHash, trackers));
}

/** Returns the piece have-map for a torrent. */
export function getTorrentPieceMap(infoHash: string): Promise<PieceMapDto> {
  return normalized(() => commands.torrentPieceMap(infoHash));
}

/** Returns recent speed-history samples for a torrent. */
export function getTorrentSpeedHistory(infoHash: string): Promise<SpeedPointDto[]> {
  return normalized(() => commands.torrentSpeedHistory(infoHash));
}

/** Sets or clears a torrent's per-torrent transfer limit override. */
export function setTorrentRateLimits(
  infoHash: string,
  limits: { downloadBps: number; uploadBps: number } | null,
): Promise<TorrentDto_Serialize> {
  return normalized(() => commands.torrentSetRateLimits(infoHash, limits));
}

/** Sets or clears a torrent's seeding-goal override. */
export function setTorrentSeedGoal(
  infoHash: string,
  goal: SeedGoalDto_Deserialize | null,
): Promise<TorrentDto_Serialize> {
  return normalized(() => commands.torrentSetSeedGoal(infoHash, goal));
}

/** Replaces the complete label set of a torrent. */
export function setTorrentLabels(
  infoHash: string,
  labels: string[],
): Promise<TorrentDto_Serialize> {
  return normalized(() => commands.torrentSetLabels(infoHash, labels));
}

/** Rewrites the queue order; `order` must contain every managed torrent once. */
export function setQueueOrder(order: string[]): Promise<void> {
  return normalized(() => commands.torrentSetQueueOrder(order)).then(() => undefined);
}

/** Creates a `.torrent` file from a local file or folder. */
export function createTorrent(
  request: CreateTorrentRequestDto_Deserialize,
): Promise<CreatedTorrentDto> {
  return normalized(() => commands.torrentCreate(request));
}

/** Lists labels currently attached to at least one torrent. */
export function listLabels(): Promise<LabelDto[]> {
  return normalized(() => commands.labelsList());
}

/** Deletes a label from every torrent. */
export function deleteLabel(name: string): Promise<boolean> {
  return normalized(() => commands.labelsDelete(name));
}

/** Returns all persisted settings. */
export function getSettings(): Promise<SettingsDto> {
  return normalized(() => commands.settingsGet());
}

/** Persists new queue limits. */
export function setQueueSettings(limits: QueueLimitsDto): Promise<SettingsDto> {
  return normalized(() => commands.settingsSetQueue(limits));
}

/** Persists new speed limits and schedule. */
export function setSpeedSettings(speed: SpeedSettingsDto): Promise<SettingsDto> {
  return normalized(() => commands.settingsSetSpeed(speed));
}

/** Persists a new default seeding goal. */
export function setSeedingSettings(goal: SeedGoalDto_Deserialize): Promise<SettingsDto> {
  return normalized(() => commands.settingsSetSeeding(goal));
}

/** Persists completion actions. */
export function setCompletionSettings(
  actions: CompletionActionsDto_Deserialize,
): Promise<SettingsDto> {
  return normalized(() => commands.settingsSetCompletion(actions));
}

/** Persists network, BitTorrent, proxy, and interface settings. */
export function setNetworkSettings(network: NetworkSettingsDto_Deserialize): Promise<SettingsDto> {
  return normalized(() => commands.settingsSetNetwork(network));
}

/** Persists download path settings. */
export function setPathsSettings(paths: PathsSettingsDto_Deserialize): Promise<SettingsDto> {
  return normalized(() => commands.settingsSetPaths(paths));
}

/** Persists UI appearance preferences. */
export function setUiSettings(ui: UiSettingsDto): Promise<SettingsDto> {
  return normalized(() => commands.settingsSetUi(ui));
}

/** Persists advanced engine settings. */
export function setAdvancedSettings(advanced: AdvancedSettingsDto): Promise<SettingsDto> {
  return normalized(() => commands.settingsSetAdvanced(advanced));
}

/** Persists watch-folder settings. */
export function setWatchSettings(watch: WatchSettingsDto_Deserialize): Promise<SettingsDto> {
  return normalized(() => commands.settingsSetWatch(watch));
}

/** Persists desktop shell preferences and reconciles the OS login item. */
export function setDesktopSettings(desktop: DesktopSettingsDto): Promise<SettingsDto> {
  return normalized(() => commands.settingsSetDesktop(desktop));
}

/** Persists mobile transfer restriction preferences. */
export function setMobileSettings(mobile: MobileSettingsDto_Deserialize): Promise<SettingsDto> {
  return normalized(() => commands.settingsSetMobile(mobile));
}

/** Returns live Android platform status, or a benign unsupported status elsewhere. */
export function getMobileStatus(): Promise<MobileStatusDto_Serialize> {
  return normalized(() => commands.mobileStatus());
}

/** Requests an Android runtime permission and returns the updated status. */
export function requestMobilePermission(
  permission: MobilePermissionDto,
): Promise<MobileStatusDto_Serialize> {
  return normalized(() => commands.mobileRequestPermission(permission));
}

/**
 * Returns the system bar and display cutout insets in CSS pixels.
 *
 * Android reports the native window insets; desktop and mock runs report
 * zeros, so callers can apply the result unconditionally.
 */
export function getSafeAreaInsets(): Promise<SafeAreaInsetsDto_Serialize> {
  return normalized(() => commands.mobileSafeAreaInsets());
}

/**
 * Returns the Android Material You system dynamic-color roles.
 *
 * Android 14+ reports complete light and dark palettes; desktop, older
 * Android releases, and failed queries report `available: false`, so callers
 * keep the seed palette.
 */
export function getDynamicColor(): Promise<DynamicColorDto_Serialize> {
  return normalized(() => commands.mobileDynamicColor());
}

/** Persists update preferences and applies them to the update controller. */
export function setUpdateSettings(update: UpdateSettingsDto): Promise<SettingsDto> {
  return normalized(() => commands.settingsSetUpdate(update));
}

/** Returns the current update status without subscribing to changes. */
export function getUpdateStatus(): Promise<UpdateStatusDto_Serialize> {
  return normalized(() => commands.updateStatus());
}

/** Snapshot returned by {@link subscribeUpdate} alongside the live channel. */
export interface UpdateSubscription {
  /** Initial update status also delivered on the channel at sequence 1. */
  snapshot: UpdateStatusDto_Serialize;
  /** Stops forwarding further envelopes to the handler. */
  close(): void;
}

/**
 * Opens the update stream: delivers the current status at seq 1 on the
 * channel and forwards transitions and coalesced download progress. Every
 * envelope must be fed into `applyUpdateEnvelope`.
 */
export async function subscribeUpdate(
  onEnvelope: (envelope: unknown) => void,
): Promise<UpdateSubscription> {
  const channel = new Channel<EventEnvelope<UpdateStreamEvent_Serialize>>();
  let closed = false;
  channel.onmessage = (envelope) => {
    if (!closed) {
      onEnvelope(envelope);
    }
  };
  const snapshot = await normalized(() => commands.updateSubscribe(channel));
  return {
    snapshot,
    close: () => {
      closed = true;
    },
  };
}

/** Starts a release check on the selected channel. */
export function checkForUpdate(): Promise<UpdateStatusDto_Serialize> {
  return normalized(() => commands.updateCheck());
}

/** Downloads, verifies, and starts installing the announced update. */
export function downloadAndInstallUpdate(): Promise<UpdateStatusDto_Serialize> {
  return normalized(() => commands.updateDownloadAndInstall());
}

/** Cancels an active update check or download. */
export function cancelUpdate(): Promise<UpdateStatusDto_Serialize> {
  return normalized(() => commands.updateCancel());
}

/** Returns the platform family the UI is running on (`desktop` or `android`). */
export function getAppPlatform(): Promise<AppPlatformDto> {
  return normalized(() => commands.appPlatform());
}

/**
 * Subscribes to Android back-button presses emitted by the Tauri app plugin.
 * The returned function unregisters the listener and stops further calls.
 */
export async function subscribeAndroidBackButton(onBack: () => void): Promise<() => Promise<void>> {
  const listener = await normalized(() => onBackButtonPress(() => onBack()));
  return () => normalized(() => listener.unregister());
}

/** Asks the Tauri shell to exit the app gracefully (Android finishes the activity). */
export function exitApp(): Promise<void> {
  return normalized(() => exit(0)).then(() => undefined);
}

/** Applies localized tray and notification labels to the desktop shell. */
export function setDesktopLabels(labels: ShellLabelsDto): Promise<void> {
  return normalized(() => commands.desktopSetLabels(labels)).then(() => undefined);
}

/** Returns the application version and bundled third-party license notices. */
export function getThirdPartyNotices(): Promise<ThirdPartyNoticesDto> {
  return normalized(() => commands.thirdPartyNotices());
}

/** Subscription returned by {@link subscribeExternalSources}. */
export interface ExternalSourceSubscription {
  /** Stops forwarding further envelopes to the handler. */
  close(): void;
}

/**
 * Subscribes to external torrent sources opened through the OS (`magnet:`
 * links and `.torrent` files). The shell sends a snapshot at seq 1 followed by
 * live sources; every envelope must be fed into the external-source
 * projection.
 */
export async function subscribeExternalSources(
  onEnvelope: (envelope: unknown) => void,
): Promise<ExternalSourceSubscription> {
  const channel = new Channel<EventEnvelope<ExternalSourceEvent_Serialize>>();
  let closed = false;
  channel.onmessage = (envelope) => {
    if (!closed) {
      onEnvelope(envelope);
    }
  };
  await normalized(() => commands.externalSourcesSubscribe(channel));
  return {
    close: () => {
      closed = true;
    },
  };
}

/** Persists search provider toggles and optional URLs (never API keys). */
export function setSearchSettings(search: SearchSettingsDto_Deserialize): Promise<SettingsDto> {
  return normalized(() => commands.settingsSetSearch(search));
}

/**
 * Runs an aggregate search across enabled providers. The Rust core cancels any
 * search already in flight when a new request arrives.
 */
export function runSearch(request: SearchRequestDto): Promise<SearchResponseDto_Serialize> {
  return normalized(() => commands.search(request));
}

/** Cancels the in-flight search, if any. */
export function cancelSearch(): Promise<void> {
  return normalized(() => commands.searchCancel()).then(() => undefined);
}

/** Resolves a validated result by provider token and opaque id, then adds it. */
export function downloadSearchResult(
  provider: string,
  resultId: string,
): Promise<TorrentDto_Serialize> {
  return normalized(() => commands.searchDownload(provider, resultId));
}

/** Returns provider configuration and readiness; API keys are never included. */
export function getSearchProviders(): Promise<SearchProviderInfoDto_Serialize[]> {
  return normalized(() => commands.searchProviders());
}

/** Stores the Prowlarr API key in the OS secret store (write-only). */
export function setProwlarrKey(apiKey: string): Promise<void> {
  return normalized(() => commands.searchSetProwlarrKey(apiKey)).then(() => undefined);
}

/** Deletes the stored Prowlarr API key. */
export function clearProwlarrKey(): Promise<void> {
  return normalized(() => commands.searchClearProwlarrKey()).then(() => undefined);
}

/** Stores the optional Torznab API key in the OS secret store (write-only). */
export function setTorznabKey(apiKey: string): Promise<void> {
  return normalized(() => commands.searchSetTorznabKey(apiKey)).then(() => undefined);
}

/** Deletes the stored Torznab API key. */
export function clearTorznabKey(): Promise<void> {
  return normalized(() => commands.searchClearTorznabKey()).then(() => undefined);
}

/** Tests the persisted Prowlarr URL and stored API key. */
export function testProwlarrConnection(): Promise<ConnectionInfoDto_Serialize> {
  return normalized(() => commands.searchTestProwlarr());
}

/** Tests the persisted Torznab URL and optional stored API key. */
export function testTorznabConnection(): Promise<ConnectionInfoDto_Serialize> {
  return normalized(() => commands.searchTestTorznab());
}

/** Source of an external-player handoff target. */
export type PlaybackExternalSource = "stream" | "local_file";

/** Snapshot returned by {@link subscribePlayback} alongside the live channel. */
export interface PlaybackSubscription {
  /** Initial active playback snapshot also delivered on the channel at sequence 1. */
  snapshot: PlaybackSnapshotDto_Serialize | null;
  /** Stops forwarding further envelopes to the handler. */
  close(): void;
}

/**
 * Opens a playback stream: delivers the initial snapshot at seq 1 on the
 * channel and forwards coalesced playback changes and progress until
 * {@link PlaybackSubscription.close} is called. Every envelope must be fed
 * into the playback store.
 */
export async function subscribePlayback(
  onEnvelope: (envelope: unknown) => void,
): Promise<PlaybackSubscription> {
  const channel = new Channel<EventEnvelope<PlaybackStreamEvent_Serialize>>();
  let closed = false;
  channel.onmessage = (envelope) => {
    if (!closed) {
      onEnvelope(envelope);
    }
  };
  const snapshot = await normalized(() => commands.playbackSubscribe(channel));
  return {
    snapshot,
    close: () => {
      closed = true;
    },
  };
}

/** Lists the playable media playlist for a torrent in natural episode order. */
export function playbackPlaylist(infoHash: string): Promise<PlaybackPlaylistEntryDto[]> {
  return normalized(() => commands.playbackPlaylist(infoHash));
}

/** Opens a playback session for one file; any previous session is persisted first. */
export function playbackOpen(
  infoHash: string,
  fileIndex: number,
  autoplay: boolean,
): Promise<PlaybackSnapshotDto_Serialize> {
  return normalized(() => commands.playbackOpen(infoHash, fileIndex, autoplay));
}

/** Closes the active playback session and persists its position. */
export function playbackClose(): Promise<void> {
  return normalized(() => commands.playbackClose()).then(() => undefined);
}

/** Dispatches a playback control intent to the active session. */
export function playbackControl(
  control: PlaybackControlDto_Deserialize,
): Promise<PlaybackSnapshotDto_Serialize> {
  return normalized(() => commands.playbackControl(control));
}

/** Applies a Tier 1 UI telemetry report for the active playback session. */
export function playbackReport(
  report: PlaybackReportDto_Deserialize,
): Promise<PlaybackSnapshotDto_Serialize | null> {
  return normalized(() => commands.playbackReport(report));
}

/** Returns the active playback snapshot, if any. */
export function playbackState(): Promise<PlaybackSnapshotDto_Serialize | null> {
  return normalized(() => commands.playbackState());
}

/** Validates and launches an external-player handoff for one torrent file. */
export function playbackExternal(
  infoHash: string,
  fileIndex: number,
  source: PlaybackExternalSource,
): Promise<ExternalHandoffDto> {
  return normalized(() => commands.playbackExternal(infoHash, fileIndex, source));
}

/** Reports the native video placeholder rectangle (CSS px); `null` hides the surface. */
export function playbackSurface(rect: PlaybackSurfaceRectDto | null): Promise<void> {
  return normalized(() => commands.playbackSurface(rect)).then(() => undefined);
}
