// Dev-only mock of the Tauri IPC boundary (T2.3, extended in Phase 3).
//
// Loaded through the dynamic import guarded by `initIpc()` in `index.ts`, so it
// only runs in Vite dev/test or `vite build --mode mock`. Production builds
// must never contain this module; `scripts/check-production-bundle.mjs` fails
// the build if its markers leak.
//
// The mock keeps an in-memory torrent queue and settings store that mirror the
// Rust validation rules and stream envelope contract (crates/swarm-ipc,
// crates/swarm-core). `?syntheticTorrents=2000` seeds a deterministic queue for
// the 2,000-row UI performance measurement. It is not a second source of truth:
// every type comes from the generated bindings.

import type { Channel } from "@tauri-apps/api/core";
import { mockIPC } from "@tauri-apps/api/mocks";

import {
  IPC_PROTOCOL_VERSION,
  type AddTorrentRequestDto_Deserialize,
  type AppError,
  type CompletionActionsDto_Deserialize,
  type CoreSnapshotDto_Serialize,
  type CoreStreamEvent_Serialize,
  type CreateTorrentRequestDto_Deserialize,
  type CreatedTorrentDto,
  type EventEnvelope,
  type GlobalStatsDto,
  type LabelDto,
  type NetworkSettingsDto_Deserialize,
  type PathsSettingsDto_Deserialize,
  type PeerDto_Serialize,
  type PieceMapDto,
  type PreviewRequest_Deserialize,
  type SampleRequest,
  type SampleResponse,
  type SampleStreamEvent,
  type SeedGoalDto_Deserialize,
  type SeedGoalDto_Serialize,
  type SettingsDto_Serialize,
  type SpeedLimitsDto,
  type SpeedPointDto,
  type SpeedSettingsDto,
  type TorrentDetailsDto_Serialize,
  type TorrentDto_Serialize,
  type TorrentFileDto,
  type TorrentPreviewDto,
  type TrackerStatusDto_Serialize,
  type UiSettingsDto,
  type WatchSettingsDto_Deserialize,
} from "./bindings";

const MOCK_IPC_MARKER = "swarm-mock-ipc";
const SAMPLE_MAX_LABEL_CHARS = 64;
const SAMPLE_MAX_INCREMENT = 1000;
const SAMPLE_SNAPSHOT_SEQ = 1;
const SAMPLE_DELTA_SEQ = 2;

const MAX_TORRENT_FILE_BYTES = 16 * 1024 * 1024;
const MAX_RATE_BPS = 4_294_967_295;
const RATIO_MAX_HUNDREDTHS = 1_000_000;
const MAX_SEED_MINUTES = 10 * 366 * 24 * 60;
const MAX_LABEL_CHARS = 64;
const MAX_PENDING_MIN = 16;
const MAX_PENDING_MAX = 65_536;
const MIN_PIECE_LENGTH = 16 * 1024;
const MAX_PIECE_LENGTH = 32 * 1024 * 1024;
const DEFAULT_DOWNLOAD_ROOT = "/home/demo/Downloads";
const MOCK_TORRENT_MARKER = "swarm-created-torrent";
const SYNTHETIC_STEP = 32;
const HISTORY_LIMIT = 60;
const TICK_MS = 1000;

const KIB = 1024;
const MIB = 1024 * KIB;
const FILE_PRIORITY_TOKENS = ["skip", "low", "normal", "high"] as const;

type MockFilePriority = (typeof FILE_PRIORITY_TOKENS)[number];

function isMockFilePriority(value: unknown): value is MockFilePriority {
  return typeof value === "string" && (FILE_PRIORITY_TOKENS as readonly string[]).includes(value);
}

const LEGAL_SAMPLE_NAMES = [
  "ubuntu-24.04.1-desktop-amd64.iso",
  "debian-12.7.0-amd64-netinst.iso",
  "Fedora-Workstation-Live-x86_64-41.iso",
  "archlinux-2024.10.01-x86_64.iso",
  "linuxmint-22-cinnamon-64bit.iso",
  "openSUSE-Tumbleweed-DVD-x86_64.iso",
  "Big Buck Bunny (2008) 1080p",
  "Sintel (2010) 1080p",
  "Tears of Steel (2012) 1080p",
  "Cosmos Laundromat (2015) 1080p",
] as const;

interface MockInternals {
  runCallback?: (id: number, data: unknown) => void;
}

interface MockFileSeed {
  readonly path: string;
  readonly length: number;
}

interface MockTorrentSeed {
  readonly infoHash: string;
  readonly name: string;
  readonly totalBytes: number;
  readonly trackers: readonly string[];
  readonly files: readonly MockFileSeed[];
  readonly private?: boolean;
}

interface MockTorrentRecord {
  readonly dto: TorrentDto_Serialize;
  readonly files: TorrentFileDto[];
  trackers: string[];
  readonly pieceLength: number;
  readonly synthetic: boolean;
  readonly speedBase: number;
}

interface Subscriber {
  readonly channel: Channel<EventEnvelope<CoreStreamEvent_Serialize>>;
  seq: number;
  readonly last: Map<string, string>;
}

function hasControlCharacter(value: string): boolean {
  for (const character of value) {
    const code = character.codePointAt(0) ?? 0;
    if (code <= 0x1f || (code >= 0x7f && code <= 0x9f)) {
      return true;
    }
  }
  return false;
}

function invalid(field: string, rule: string, extra: Record<string, string> = {}): AppError {
  return {
    code: "invalid_request",
    message_key: "error.ipc.invalid_request",
    details: { field, rule, ...extra },
  };
}

function fail(field: string, rule: string): never {
  throw invalid(field, rule);
}

function torrentNotFound(infoHash: string): AppError {
  return {
    code: "torrent_not_found",
    message_key: "error.core.torrent_not_found",
    details: { info_hash: infoHash },
  };
}

function torrentExists(infoHash: string): AppError {
  return {
    code: "torrent_exists",
    message_key: "error.core.torrent_exists",
    details: { info_hash: infoHash },
  };
}

function invalidMagnet(rule: string): AppError {
  return {
    code: "invalid_magnet",
    message_key: "error.domain.invalid_magnet",
    details: { rule },
  };
}

function validateRequest(request: SampleRequest): AppError | null {
  const labelLength = [...request.label].length;
  if (request.label.trim().length === 0) {
    return invalid("label", "empty");
  }
  if (labelLength > SAMPLE_MAX_LABEL_CHARS) {
    return invalid("label", "too_long", { limit: String(SAMPLE_MAX_LABEL_CHARS) });
  }
  if (hasControlCharacter(request.label)) {
    return invalid("label", "control_character");
  }
  if (
    !Number.isInteger(request.increment) ||
    request.increment < 1 ||
    request.increment > SAMPLE_MAX_INCREMENT
  ) {
    return invalid("increment", "out_of_range", {
      min: "1",
      max: String(SAMPLE_MAX_INCREMENT),
    });
  }
  return null;
}

function isChannelLike<T>(value: unknown): value is Channel<T> {
  return (
    typeof value === "object" &&
    value !== null &&
    "id" in value &&
    typeof (value as { id?: unknown }).id === "number"
  );
}

function deliver<M>(channel: Channel<M>, index: number, message: M): void {
  const scope = window as unknown as { __TAURI_INTERNALS__?: MockInternals };
  const internals = scope.__TAURI_INTERNALS__;
  if (internals === undefined || typeof internals.runCallback !== "function") {
    throw new Error(`${MOCK_IPC_MARKER}: mock IPC internals are not installed`);
  }
  internals.runCallback(channel.id, { index, message });
}

function handleSampleRoundtrip(payload: unknown): SampleResponse {
  if (typeof payload !== "object" || payload === null) {
    throw new Error(`${MOCK_IPC_MARKER}: missing command payload`);
  }
  const { request, onEvent } = payload as { request?: unknown; onEvent?: unknown };
  if (typeof request !== "object" || request === null) {
    throw new Error(`${MOCK_IPC_MARKER}: missing sample request`);
  }
  if (!isChannelLike<EventEnvelope<SampleStreamEvent>>(onEvent)) {
    throw new Error(`${MOCK_IPC_MARKER}: missing event channel`);
  }
  const sampleRequest = request as SampleRequest;
  const error = validateRequest(sampleRequest);
  if (error !== null) {
    throw error;
  }

  const emittedAtMs = Date.now();
  const snapshot: EventEnvelope<SampleStreamEvent> = {
    protocolVersion: IPC_PROTOCOL_VERSION,
    seq: SAMPLE_SNAPSHOT_SEQ,
    emittedAtMs,
    payload: { type: "snapshot", snapshot: { label: sampleRequest.label, counter: 0 } },
  };
  const delta: EventEnvelope<SampleStreamEvent> = {
    protocolVersion: IPC_PROTOCOL_VERSION,
    seq: SAMPLE_DELTA_SEQ,
    emittedAtMs,
    payload: { type: "delta", delta: { counterDelta: sampleRequest.increment } },
  };
  deliver(onEvent, 0, snapshot);
  deliver(onEvent, 1, delta);
  return {
    label: sampleRequest.label,
    counter: sampleRequest.increment,
    snapshotSeq: SAMPLE_SNAPSHOT_SEQ,
    deltaSeq: SAMPLE_DELTA_SEQ,
  };
}

function cloneJson<T>(value: T): T {
  return JSON.parse(JSON.stringify(value)) as T;
}

function seedRandom(seed: number): () => number {
  let state = seed >>> 0;
  return () => {
    state = (state + 0x6d2b79f5) >>> 0;
    let mixed = Math.imul(state ^ (state >>> 15), 1 | state);
    mixed = (mixed + Math.imul(mixed ^ (mixed >>> 7), 61 | mixed)) ^ mixed;
    return ((mixed ^ (mixed >>> 14)) >>> 0) / 4_294_967_296;
  };
}

function fnv1a(values: number[]): number {
  let hash = 0x811c9dc5;
  for (const value of values) {
    hash ^= value & 0xff;
    hash = Math.imul(hash, 0x01000193) >>> 0;
  }
  return hash >>> 0;
}

function hashChunk(value: number): string {
  let state = value >>> 0;
  let out = "";
  for (let part = 0; part < 5; part += 1) {
    state = Math.imul(state ^ (state >>> 13), 0x5bd1e995) >>> 0;
    state = (state ^ (state >>> 15)) >>> 0;
    out += state.toString(16).padStart(8, "0");
  }
  return out.slice(0, 40);
}

function hashFromBytes(bytes: number[]): string {
  const forward = fnv1a(bytes);
  const backward = fnv1a([...bytes].reverse());
  return `${hashChunk(forward)}${hashChunk(backward)}`.slice(0, 40);
}

function hashFromText(text: string): string {
  const bytes: number[] = [];
  for (let index = 0; index < text.length; index += 1) {
    bytes.push(text.charCodeAt(index) & 0xff);
  }
  return hashFromBytes(bytes);
}

function isAbsolutePath(value: string): boolean {
  return value.startsWith("/") || /^[A-Za-z]:[\\/]/.test(value) || value.startsWith("\\\\");
}

function hasParentSegment(value: string): boolean {
  return value.split(/[\\/]+/).includes("..");
}

function validateDirectoryPath(value: string, field: string): void {
  if (value.length === 0 || !isAbsolutePath(value) || hasParentSegment(value)) {
    fail(field, "invalid_root");
  }
}

function baseName(value: string): string {
  const trimmed = value.replace(/[\\/]+$/u, "");
  const segments = trimmed.split(/[\\/]/u);
  return segments[segments.length - 1] ?? "";
}

function defaultSettings(): SettingsDto_Serialize {
  return {
    queue: { maxActiveDownloads: 3, maxActiveSeeds: 3 },
    speed: {
      normal: { downloadBps: 0, uploadBps: 0 },
      alternate: { downloadBps: 512 * KIB, uploadBps: 128 * KIB },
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
  };
}

function validateTrackerUrl(raw: string): string {
  if (raw.length === 0) {
    fail("trackers", "empty");
  }
  if (raw.length > 2048) {
    fail("trackers", "too_long");
  }
  if (hasControlCharacter(raw) || /\s/u.test(raw)) {
    fail("trackers", "invalid_character");
  }
  let parsed: URL;
  try {
    parsed = new URL(raw);
  } catch {
    fail("trackers", "unparseable");
  }
  const scheme = parsed.protocol.slice(0, -1);
  if (scheme === "udp") {
    if (parsed.port === "") {
      fail("trackers", "missing_port");
    }
  } else if (scheme !== "http" && scheme !== "https") {
    fail("trackers", "scheme");
  }
  if (parsed.hostname === "") {
    fail("trackers", "missing_host");
  }
  if (parsed.username !== "" || parsed.password !== "") {
    fail("trackers", "credentials");
  }
  return parsed.toString();
}

function validateTrackerList(trackers: readonly string[]): string[] {
  if (trackers.length > 64) {
    fail("trackers", "too_many");
  }
  const normalized: string[] = [];
  for (const tracker of trackers) {
    const url = validateTrackerUrl(tracker);
    if (!normalized.includes(url)) {
      normalized.push(url);
    }
  }
  return normalized;
}

function validateProxyUrl(raw: string): void {
  if (raw.length === 0) {
    fail("proxy_url", "empty");
  }
  if (raw.length > 2048) {
    fail("proxy_url", "too_long");
  }
  if (hasControlCharacter(raw) || /\s/u.test(raw)) {
    fail("proxy_url", "invalid_character");
  }
  let parsed: URL;
  try {
    parsed = new URL(raw);
  } catch {
    fail("proxy_url", "unparseable");
  }
  const scheme = parsed.protocol.slice(0, -1);
  if (scheme !== "socks5" && scheme !== "socks5h") {
    fail("proxy_url", "scheme");
  }
  if (parsed.hostname === "") {
    fail("proxy_url", "missing_host");
  }
  if (parsed.port === "") {
    fail("proxy_url", "missing_port");
  }
  if (parsed.username !== "" || parsed.password !== "") {
    fail("proxy_url", "credentials");
  }
  if (parsed.pathname !== "" && parsed.pathname !== "/") {
    fail("proxy_url", "path");
  }
  if (parsed.search !== "" || parsed.hash !== "") {
    fail("proxy_url", "extra_component");
  }
}

function validateInterfaceName(raw: string): void {
  if (raw.length === 0) {
    fail("bind_device_name", "empty");
  }
  if (raw.length > 128) {
    fail("bind_device_name", "too_long");
  }
  if (hasControlCharacter(raw)) {
    fail("bind_device_name", "invalid_character");
  }
  if (raw.trim() !== raw) {
    fail("bind_device_name", "whitespace");
  }
}

function validateSpeedLimits(limits: SpeedLimitsDto, fieldDown: string, fieldUp: string): void {
  const check = (value: number, field: string): void => {
    if (!Number.isInteger(value) || value < 0 || value > MAX_RATE_BPS) {
      fail(field, "out_of_range");
    }
  };
  check(limits.downloadBps, fieldDown);
  check(limits.uploadBps, fieldUp);
}

function validateSeedGoal(goal: SeedGoalDto_Deserialize): SeedGoalDto_Serialize {
  let ratio: number | null = null;
  if (goal.ratio !== null && goal.ratio !== undefined) {
    if (!Number.isFinite(goal.ratio) || goal.ratio <= 0) {
      fail("ratio", "zero");
    }
    const scaled = Math.round(goal.ratio * 100);
    if (scaled > RATIO_MAX_HUNDREDTHS) {
      fail("ratio", "out_of_range");
    }
    if (scaled === 0) {
      fail("ratio", "zero");
    }
    ratio = scaled / 100;
  }
  const minutes = goal.timeMinutes ?? null;
  if (minutes !== null) {
    if (!Number.isInteger(minutes) || minutes < 0) {
      fail("time_minutes", "invalid");
    }
    if (minutes === 0) {
      fail("time_minutes", "zero");
    }
    if (minutes > MAX_SEED_MINUTES) {
      fail("time_minutes", "too_large");
    }
  }
  if (goal.action !== "pause" && goal.action !== "remove") {
    fail("action", "invalid");
  }
  return { ratio, timeMinutes: minutes, action: goal.action };
}

function compareLabels(left: string, right: string): number {
  const foldedLeft = left.toLowerCase();
  const foldedRight = right.toLowerCase();
  if (foldedLeft < foldedRight) {
    return -1;
  }
  if (foldedLeft > foldedRight) {
    return 1;
  }
  if (left < right) {
    return -1;
  }
  if (left > right) {
    return 1;
  }
  return 0;
}

function parseMockTorrentBytes(bytes: number[]): MockTorrentSeed | null {
  try {
    const text = new TextDecoder().decode(new Uint8Array(bytes));
    const parsed: unknown = JSON.parse(text);
    if (typeof parsed !== "object" || parsed === null) {
      return null;
    }
    const record = parsed as Record<string, unknown>;
    if (record["mock"] !== MOCK_TORRENT_MARKER) {
      return null;
    }
    const infoHash = record["infoHash"];
    const name = record["name"];
    const totalBytes = record["totalBytes"];
    const files = record["files"];
    const trackers = record["trackers"];
    if (
      typeof infoHash !== "string" ||
      !/^[0-9a-f]{40}$/u.test(infoHash) ||
      typeof name !== "string" ||
      typeof totalBytes !== "number" ||
      !Array.isArray(files) ||
      !Array.isArray(trackers)
    ) {
      return null;
    }
    const seeds: MockFileSeed[] = [];
    for (const file of files) {
      if (typeof file !== "object" || file === null) {
        return null;
      }
      const entry = file as Record<string, unknown>;
      if (typeof entry["path"] !== "string" || typeof entry["length"] !== "number") {
        return null;
      }
      seeds.push({ path: entry["path"], length: entry["length"] });
    }
    if (seeds.length === 0 || !trackers.every((item) => typeof item === "string")) {
      return null;
    }
    return {
      infoHash,
      name,
      totalBytes,
      trackers: trackers as string[],
      files: seeds,
      private: record["private"] === true,
    };
  } catch {
    return null;
  }
}

function encodeMockTorrentBytes(seed: MockTorrentSeed): number[] {
  const payload = JSON.stringify({
    mock: MOCK_TORRENT_MARKER,
    infoHash: seed.infoHash,
    name: seed.name,
    totalBytes: seed.totalBytes,
    trackers: seed.trackers,
    files: seed.files.map((file) => ({ path: file.path, length: file.length })),
    private: seed.private === true,
  });
  return [...new TextEncoder().encode(payload)];
}

class MockBackend {
  private settings: SettingsDto_Serialize = defaultSettings();
  private readonly torrents = new Map<string, MockTorrentRecord>();
  private order: string[] = [];
  private readonly subscribers: Subscriber[] = [];
  private readonly labelCanonical = new Map<string, string>();
  private readonly globalHistory: SpeedPointDto[] = [];
  private readonly syntheticCount: number;
  private ticker: ReturnType<typeof setInterval> | null = null;
  private readonly recheckUntilTick = new Map<string, number>();
  private tickCount = 0;
  private createdCounter = 0;

  constructor() {
    const scope = typeof window === "undefined" ? undefined : window.location.search;
    const params = new URLSearchParams(scope ?? "");
    const requested = Number(params.get("syntheticTorrents") ?? "0");
    const count = Number.isInteger(requested) && requested > 0 ? Math.min(requested, 5000) : 0;
    this.syntheticCount = count;
    if (count > 0) {
      this.seedSynthetic(count);
    }
  }

  dispatch(cmd: string, payload: unknown): unknown {
    if (cmd === "ipc_sample_roundtrip") {
      return handleSampleRoundtrip(payload);
    }
    const body: Record<string, unknown> =
      typeof payload === "object" && payload !== null ? (payload as Record<string, unknown>) : {};
    switch (cmd) {
      case "core_subscribe":
        return this.coreSubscribe(body);
      case "core_stats":
        return this.coreStats();
      case "torrent_list":
        return this.listDtos();
      case "torrent_get":
        return this.getTorrentDto(String(body["infoHash"] ?? ""));
      case "torrent_preview":
        return this.preview(body["request"] as PreviewRequest_Deserialize);
      case "torrent_add":
        return this.addTorrent(body["request"] as AddTorrentRequestDto_Deserialize);
      case "torrent_pause":
        return this.mutateState(String(body["infoHash"] ?? ""), "pause");
      case "torrent_resume":
        return this.mutateState(String(body["infoHash"] ?? ""), "resume");
      case "torrent_force_start":
        return this.mutateState(String(body["infoHash"] ?? ""), "force_start");
      case "torrent_force_recheck":
        return this.mutateState(String(body["infoHash"] ?? ""), "recheck");
      case "torrent_remove":
        return this.removeTorrent(String(body["infoHash"] ?? ""));
      case "torrent_set_file_selection":
        return this.setFileSelection(
          String(body["infoHash"] ?? ""),
          body["files"] as number[] | null,
        );
      case "torrent_set_file_priorities":
        return this.setFilePriorities(
          String(body["infoHash"] ?? ""),
          body["priorities"] as string[],
        );
      case "torrent_details":
        return this.details(String(body["infoHash"] ?? ""));
      case "torrent_peers":
        return this.peers(this.record(String(body["infoHash"] ?? "")));
      case "torrent_trackers":
        return [...this.record(String(body["infoHash"] ?? "")).trackers];
      case "torrent_set_trackers":
        return this.setTrackers(String(body["infoHash"] ?? ""), body["trackers"] as string[]);
      case "torrent_piece_map":
        return this.pieceMap(this.record(String(body["infoHash"] ?? "")));
      case "torrent_speed_history":
        return this.speedHistory(this.record(String(body["infoHash"] ?? "")));
      case "torrent_set_rate_limits":
        return this.setRateLimits(
          String(body["infoHash"] ?? ""),
          body["limits"] as SpeedLimitsDto | null,
        );
      case "torrent_set_seed_goal":
        return this.setSeedGoal(
          String(body["infoHash"] ?? ""),
          body["goal"] as SeedGoalDto_Deserialize | null,
        );
      case "torrent_set_labels":
        return this.setLabels(String(body["infoHash"] ?? ""), body["labels"] as string[]);
      case "torrent_set_queue_order":
        return this.setQueueOrder(body["order"] as string[]);
      case "torrent_create":
        return this.createTorrent(body["request"] as CreateTorrentRequestDto_Deserialize);
      case "labels_list":
        return this.labelsList();
      case "labels_delete":
        return this.deleteLabel(String(body["name"] ?? ""));
      case "settings_get":
        return cloneJson(this.settings);
      case "settings_set_queue":
        return this.setQueue(body["limits"]);
      case "settings_set_speed":
        return this.setSpeed(body["speed"] as SpeedSettingsDto);
      case "settings_set_seeding":
        return this.setSeeding(body["goal"] as SeedGoalDto_Deserialize);
      case "settings_set_completion":
        return this.setCompletion(body["actions"] as CompletionActionsDto_Deserialize);
      case "settings_set_network":
        return this.setNetwork(body["network"] as NetworkSettingsDto_Deserialize);
      case "settings_set_paths":
        return this.setPaths(body["paths"] as PathsSettingsDto_Deserialize);
      case "settings_set_ui":
        return this.setUi(body["ui"] as UiSettingsDto);
      case "settings_set_advanced":
        return this.setAdvanced(body["advanced"] as { maxPendingIncomingHandshakeChecks: number });
      case "settings_set_watch":
        return this.setWatch(body["watch"] as WatchSettingsDto_Deserialize);
      default:
        throw new Error(`${MOCK_IPC_MARKER}: unsupported command ${cmd}`);
    }
  }

  // --- Stream -------------------------------------------------------------

  private coreSubscribe(body: Record<string, unknown>): CoreSnapshotDto_Serialize {
    const channel = body["onEvent"];
    if (!isChannelLike<EventEnvelope<CoreStreamEvent_Serialize>>(channel)) {
      throw new Error(`${MOCK_IPC_MARKER}: missing event channel`);
    }
    this.ensureTicker();
    const torrents = this.listDtos();
    const snapshot: CoreSnapshotDto_Serialize = { torrents };
    const last = new Map<string, string>();
    for (const row of torrents) {
      last.set(row.infoHash, JSON.stringify(row));
    }
    const subscriber: Subscriber = { channel, seq: 1, last };
    const envelope: EventEnvelope<CoreStreamEvent_Serialize> = {
      protocolVersion: IPC_PROTOCOL_VERSION,
      seq: 1,
      emittedAtMs: Date.now(),
      payload: { type: "snapshot", snapshot: cloneJson(snapshot) },
    };
    deliver(channel, 0, envelope);
    this.subscribers.push(subscriber);
    return snapshot;
  }

  private broadcast(): void {
    if (this.subscribers.length === 0) {
      return;
    }
    this.syncPositions();
    const rows = this.listDtos();
    const current = new Map<string, string>();
    for (const row of rows) {
      current.set(row.infoHash, JSON.stringify(row));
    }
    for (const subscriber of this.subscribers) {
      const upserted: TorrentDto_Serialize[] = [];
      const removed: string[] = [];
      const present = new Set<string>();
      for (const row of rows) {
        present.add(row.infoHash);
        if (subscriber.last.get(row.infoHash) !== current.get(row.infoHash)) {
          upserted.push(row);
        }
      }
      for (const hash of subscriber.last.keys()) {
        if (!present.has(hash)) {
          removed.push(hash);
        }
      }
      if (upserted.length === 0 && removed.length === 0) {
        continue;
      }
      subscriber.last.clear();
      for (const [hash, json] of current) {
        subscriber.last.set(hash, json);
      }
      subscriber.seq += 1;
      const envelope: EventEnvelope<CoreStreamEvent_Serialize> = {
        protocolVersion: IPC_PROTOCOL_VERSION,
        seq: subscriber.seq,
        emittedAtMs: Date.now(),
        payload: {
          type: "delta",
          delta: {
            upserted: cloneJson(upserted),
            removed: [...removed],
          },
        },
      };
      deliver(subscriber.channel, subscriber.seq - 1, envelope);
    }
  }

  // --- Torrent rows -------------------------------------------------------

  private defaultRoot(): string {
    return this.settings.paths.downloadRoot ?? DEFAULT_DOWNLOAD_ROOT;
  }

  private listDtos(): TorrentDto_Serialize[] {
    this.syncPositions();
    const rows: TorrentDto_Serialize[] = [];
    for (const hash of this.order) {
      const record = this.torrents.get(hash);
      if (record !== undefined) {
        rows.push(cloneJson(record.dto));
      }
    }
    return rows;
  }

  private parseHash(raw: string): string {
    const trimmed = raw.trim().toLowerCase();
    if (!/^[0-9a-f]{40}$/u.test(trimmed)) {
      fail("info_hash", "invalid");
    }
    return trimmed;
  }

  private record(rawHash: string): MockTorrentRecord {
    const hash = this.parseHash(rawHash);
    const record = this.torrents.get(hash);
    if (record === undefined) {
      throw torrentNotFound(hash);
    }
    return record;
  }

  private getTorrentDto(rawHash: string): TorrentDto_Serialize {
    return cloneJson(this.record(rawHash).dto);
  }

  private syncPositions(): void {
    this.order.forEach((hash, index) => {
      const record = this.torrents.get(hash);
      if (record !== undefined) {
        record.dto.queuePosition = index;
      }
    });
  }

  private refreshDerived(record: MockTorrentRecord): void {
    const dto = record.dto;
    const total = dto.totalBytes;
    dto.progress = total > 0 ? Math.min(100, (dto.progressBytes / total) * 100) : 0;
    dto.ratio = dto.downloadedBytes > 0 ? dto.uploadedBytes / dto.downloadedBytes : 0;
    dto.etaSeconds =
      dto.state === "downloading" && dto.downloadSpeedBps > 0
        ? Math.ceil(Math.max(0, total - dto.progressBytes) / dto.downloadSpeedBps)
        : null;
    const complete = total > 0 && dto.progressBytes >= total;
    dto.finished = complete;
  }

  private resolveSource(
    kind: string,
    text: string,
    fileBytes: number[] | null | undefined,
  ): MockTorrentSeed {
    if (kind === "file") {
      if (fileBytes === null || fileBytes === undefined) {
        fail("file", "missing");
      }
      if (fileBytes.length === 0) {
        fail("file", "empty");
      }
      if (fileBytes.length > MAX_TORRENT_FILE_BYTES) {
        fail("file", "too_large");
      }
      const parsed = parseMockTorrentBytes(fileBytes);
      if (parsed !== null) {
        return parsed;
      }
      const infoHash = hashFromBytes(fileBytes);
      const name = `manual-${infoHash.slice(0, 8)}.bin`;
      const length = 64 * MIB;
      return {
        infoHash,
        name,
        totalBytes: length,
        trackers: [],
        files: [{ path: name, length }],
      };
    }
    if (kind === "magnet") {
      const trimmed = text.trim();
      if (trimmed.length === 0) {
        fail("source", "empty");
      }
      if (!trimmed.startsWith("magnet:?")) {
        throw invalidMagnet("not_magnet");
      }
      const query = trimmed.slice("magnet:?".length);
      const params = new URLSearchParams(query);
      const xts = params.getAll("xt");
      let infoHash: string | null = null;
      for (const xt of xts) {
        const match = /^urn:btih:([0-9a-fA-F]{40})$/u.exec(xt);
        if (match?.[1] !== undefined) {
          infoHash = match[1].toLowerCase();
          break;
        }
      }
      if (infoHash === null) {
        throw invalidMagnet("missing_info_hash");
      }
      const displayName = params.get("dn")?.trim();
      const name =
        displayName !== undefined && displayName.length > 0
          ? displayName
          : `magnet-${infoHash.slice(0, 8)}.bin`;
      const trackers = params
        .getAll("tr")
        .map((tracker) => tracker.trim())
        .filter((tracker) => tracker.length > 0);
      const length = 128 * MIB;
      return {
        infoHash,
        name,
        totalBytes: length,
        trackers,
        files: [{ path: name, length }],
      };
    }
    if (kind === "url") {
      const trimmed = text.trim();
      if (trimmed.length === 0) {
        fail("source", "empty");
      }
      let parsed: URL;
      try {
        parsed = new URL(trimmed);
      } catch {
        fail("url", "unparseable");
      }
      if (parsed.protocol !== "http:" && parsed.protocol !== "https:") {
        fail("url", "scheme");
      }
      if (parsed.hostname === "") {
        fail("url", "missing_host");
      }
      if (parsed.username !== "" || parsed.password !== "") {
        fail("url", "credentials");
      }
      const infoHash = hashFromText(trimmed);
      const lastSegment = baseName(parsed.pathname).replace(/\.torrent$/iu, "");
      const derived = lastSegment.length > 0 ? decodeURIComponent(lastSegment) : "";
      const name = derived.length > 0 ? derived : `release-${infoHash.slice(0, 8)}`;
      const length = 96 * MIB;
      return {
        infoHash,
        name,
        totalBytes: length,
        trackers: [],
        files: [{ path: `${name}.bin`, length }],
      };
    }
    fail("source_kind", "invalid");
  }

  private resolveTrackers(extra: readonly string[], seed: MockTorrentSeed): string[] {
    const normalized = validateTrackerList(extra);
    const merged = [...seed.trackers];
    for (const tracker of normalized) {
      if (!merged.includes(tracker)) {
        merged.push(tracker);
      }
    }
    return merged;
  }

  private preview(request: PreviewRequest_Deserialize): TorrentPreviewDto {
    const seed = this.resolveSource(request.sourceKind, request.source, request.fileBytes);
    const requestedFolder = (request.outputFolder ?? "").trim();
    if (requestedFolder.length > 0) {
      validateDirectoryPath(requestedFolder, "output_folder");
    }
    const outputFolder = requestedFolder.length > 0 ? requestedFolder : this.defaultRoot();
    const trackers = this.resolveTrackers(request.trackers, seed);
    const files: TorrentFileDto[] = seed.files.map((file, index) => ({
      index,
      path: file.path,
      length: file.length,
      selected: true,
      priority: "normal",
    }));
    const totalBytes = seed.files.reduce((sum, file) => sum + file.length, 0);
    return {
      infoHash: seed.infoHash,
      name: seed.name,
      outputFolder,
      files,
      totalBytes,
      trackers,
    };
  }

  private addTorrent(request: AddTorrentRequestDto_Deserialize): TorrentDto_Serialize {
    const seed = this.resolveSource(request.sourceKind, request.source, request.fileBytes);
    if (this.torrents.has(seed.infoHash)) {
      throw torrentExists(seed.infoHash);
    }
    const requestedFolder = (request.outputFolder ?? "").trim();
    if (requestedFolder.length > 0) {
      validateDirectoryPath(requestedFolder, "output_folder");
    }
    const outputFolder = requestedFolder.length > 0 ? requestedFolder : this.defaultRoot();
    const trackers = this.resolveTrackers(request.trackers, seed);
    const selection = request.fileSelection ?? null;
    const requestedPriorities = request.filePriorities ?? null;
    if (requestedPriorities !== null) {
      if (selection !== null) {
        fail("file_selection", "priority_conflict");
      }
      if (requestedPriorities.length !== seed.files.length) {
        fail("file_selection", "priority_count");
      }
      for (const token of requestedPriorities) {
        if (!isMockFilePriority(token)) {
          fail("file_priorities", "invalid");
        }
      }
    }
    const selected = new Set<number>();
    if (requestedPriorities !== null) {
      requestedPriorities.forEach((token, index) => {
        if (token !== "skip") {
          selected.add(index);
        }
      });
    } else if (selection === null) {
      for (const index of seed.files.keys()) {
        selected.add(index);
      }
    } else {
      for (const index of selection) {
        if (!Number.isInteger(index) || index < 0 || index >= seed.files.length) {
          fail("file_selection", "out_of_range");
        }
        selected.add(index);
      }
    }
    const files: TorrentFileDto[] = seed.files.map((file, index) => {
      const priority = isMockFilePriority(requestedPriorities?.[index])
        ? requestedPriorities[index]
        : selected.has(index)
          ? "normal"
          : "skip";
      return {
        index,
        path: file.path,
        length: file.length,
        selected: selected.has(index),
        priority,
      };
    });
    const totalBytes = files
      .filter((file) => file.selected)
      .reduce((sum, file) => sum + file.length, 0);
    const numeric = Number.parseInt(seed.infoHash.slice(0, 4), 16);
    const synthetic = this.syntheticCount > 0;
    const speedBase = 2 * MIB + (numeric % 4) * 256 * KIB;
    const now = Date.now();
    const record: MockTorrentRecord = {
      dto: {
        infoHash: seed.infoHash,
        name: seed.name,
        outputFolder,
        queuePosition: this.order.length,
        state: "downloading",
        forceStart: request.forceStart,
        totalBytes,
        progressBytes: 0,
        downloadedBytes: 0,
        uploadedBytes: 0,
        downloadSpeedBps: speedBase,
        uploadSpeedBps: 128 * KIB,
        finished: false,
        progress: 0,
        ratio: 0,
        etaSeconds: totalBytes > 0 ? Math.ceil(totalBytes / speedBase) : null,
        seedGoal: cloneJson(this.settings.seeding),
        seedGoalReached: false,
        labels: [],
        addedAtMs: now,
        rateLimits: null,
      },
      files,
      trackers,
      pieceLength: 256 * KIB,
      synthetic: false,
      speedBase,
    };
    void synthetic;
    this.torrents.set(seed.infoHash, record);
    this.order.push(seed.infoHash);
    this.syncPositions();
    this.ensureTicker();
    this.broadcast();
    return cloneJson(record.dto);
  }

  private mutateState(rawHash: string, action: string): TorrentDto_Serialize {
    const record = this.record(rawHash);
    const dto = record.dto;
    if (action === "pause") {
      dto.state = "paused";
      dto.downloadSpeedBps = 0;
      dto.uploadSpeedBps = 0;
    } else if (action === "resume") {
      dto.forceStart = false;
      const active = dto.progressBytes >= dto.totalBytes && dto.totalBytes > 0;
      dto.state = active ? "seeding" : "downloading";
      if (active) {
        dto.uploadSpeedBps = 128 * KIB;
        dto.downloadSpeedBps = 0;
      } else {
        dto.downloadSpeedBps = record.speedBase;
        dto.uploadSpeedBps = 64 * KIB;
      }
    } else if (action === "force_start") {
      dto.forceStart = true;
      const active = dto.progressBytes >= dto.totalBytes && dto.totalBytes > 0;
      dto.state = active ? "seeding" : "downloading";
      if (active) {
        dto.uploadSpeedBps = 192 * KIB;
        dto.downloadSpeedBps = 0;
      } else {
        dto.downloadSpeedBps = record.speedBase;
        dto.uploadSpeedBps = 64 * KIB;
      }
    } else if (action === "recheck" && dto.state !== "paused") {
      // Rechecking lasts a couple of ticks so clients can observe the state.
      dto.state = "checking";
      dto.downloadSpeedBps = 0;
      dto.uploadSpeedBps = 0;
      this.recheckUntilTick.set(dto.infoHash, this.tickCount + 2);
    }
    this.refreshDerived(record);
    this.broadcast();
    return cloneJson(dto);
  }

  private removeTorrent(rawHash: string): null {
    const record = this.record(rawHash);
    this.torrents.delete(record.dto.infoHash);
    this.recheckUntilTick.delete(record.dto.infoHash);
    this.order = this.order.filter((hash) => hash !== record.dto.infoHash);
    this.syncPositions();
    this.broadcast();
    return null;
  }

  private applyMockPriorities(
    record: MockTorrentRecord,
    priorities: readonly MockFilePriority[],
  ): void {
    if (priorities.length !== record.files.length) {
      fail("file_selection", "priority_count");
    }
    record.files.forEach((file, index) => {
      const priority = priorities[index] ?? "normal";
      file.priority = priority;
      file.selected = priority !== "skip";
    });
    const total = record.files
      .filter((file) => file.selected)
      .reduce((sum, file) => sum + file.length, 0);
    record.dto.totalBytes = total;
    record.dto.progressBytes = Math.min(record.dto.progressBytes, total);
    this.refreshDerived(record);
  }

  private setFileSelection(rawHash: string, files: number[] | null): TorrentDto_Serialize {
    const record = this.record(rawHash);
    let chosen: Set<number> | null = null;
    if (files !== null) {
      chosen = new Set<number>();
      for (const index of files) {
        if (!Number.isInteger(index) || index < 0 || index >= record.files.length) {
          fail("file_selection", "out_of_range");
        }
        chosen.add(index);
      }
    }
    for (const file of record.files) {
      const selected = chosen === null || chosen.has(file.index);
      file.selected = selected;
      if (selected) {
        if (file.priority === "skip") {
          file.priority = "normal";
        }
      } else {
        file.priority = "skip";
      }
    }
    const total = record.files
      .filter((file) => file.selected)
      .reduce((sum, file) => sum + file.length, 0);
    record.dto.totalBytes = total;
    record.dto.progressBytes = Math.min(record.dto.progressBytes, total);
    this.refreshDerived(record);
    this.broadcast();
    return cloneJson(record.dto);
  }

  private setFilePriorities(rawHash: string, rawPriorities: string[]): TorrentDto_Serialize {
    const record = this.record(rawHash);
    if (!Array.isArray(rawPriorities)) {
      fail("file_priorities", "invalid");
    }
    const priorities: MockFilePriority[] = [];
    for (const token of rawPriorities) {
      if (!isMockFilePriority(token)) {
        fail("file_priorities", "invalid");
      }
      priorities.push(token);
    }
    this.applyMockPriorities(record, priorities);
    this.broadcast();
    return cloneJson(record.dto);
  }

  private setTrackers(rawHash: string, trackers: string[]): TorrentDto_Serialize {
    const record = this.record(rawHash);
    record.trackers = validateTrackerList(trackers);
    this.broadcast();
    return cloneJson(record.dto);
  }

  private setRateLimits(rawHash: string, limits: SpeedLimitsDto | null): TorrentDto_Serialize {
    const record = this.record(rawHash);
    if (limits === null) {
      record.dto.rateLimits = null;
    } else {
      validateSpeedLimits(limits, "download_bps", "upload_bps");
      const empty = limits.downloadBps === 0 && limits.uploadBps === 0;
      record.dto.rateLimits = empty
        ? null
        : { downloadBps: limits.downloadBps, uploadBps: limits.uploadBps };
    }
    this.broadcast();
    return cloneJson(record.dto);
  }

  private setSeedGoal(rawHash: string, goal: SeedGoalDto_Deserialize | null): TorrentDto_Serialize {
    const record = this.record(rawHash);
    record.dto.seedGoal = goal === null ? cloneJson(this.settings.seeding) : validateSeedGoal(goal);
    record.dto.seedGoalReached = false;
    this.broadcast();
    return cloneJson(record.dto);
  }

  private normalizeLabelText(raw: string): string {
    const trimmed = raw.trim();
    if (trimmed.length === 0) {
      fail("label", "empty");
    }
    if (hasControlCharacter(trimmed)) {
      fail("label", "control_character");
    }
    if ([...trimmed].length > MAX_LABEL_CHARS) {
      fail("label", "too_long");
    }
    return trimmed;
  }

  private canonicalLabel(name: string): string {
    const key = name.toLowerCase();
    const existing = this.labelCanonical.get(key);
    if (existing !== undefined) {
      return existing;
    }
    this.labelCanonical.set(key, name);
    return name;
  }

  private setLabels(rawHash: string, labels: string[]): TorrentDto_Serialize {
    const record = this.record(rawHash);
    const deduped = new Map<string, string>();
    for (const raw of labels) {
      const trimmed = this.normalizeLabelText(raw);
      const key = trimmed.toLowerCase();
      if (!deduped.has(key)) {
        deduped.set(key, this.canonicalLabel(trimmed));
      }
    }
    record.dto.labels = [...deduped.values()].sort(compareLabels);
    this.broadcast();
    return cloneJson(record.dto);
  }

  private labelsList(): LabelDto[] {
    const counts = new Map<string, number>();
    for (const record of this.torrents.values()) {
      for (const label of record.dto.labels) {
        const canonical = this.canonicalLabel(label);
        counts.set(canonical, (counts.get(canonical) ?? 0) + 1);
      }
    }
    return [...counts.entries()]
      .map(([name, count]) => ({ name, count }))
      .sort((left, right) => compareLabels(left.name, right.name));
  }

  private deleteLabel(rawName: string): boolean {
    const trimmed = this.normalizeLabelText(rawName);
    const key = trimmed.toLowerCase();
    const canonical = this.labelCanonical.get(key);
    this.labelCanonical.delete(key);
    let changed = false;
    for (const record of this.torrents.values()) {
      const filtered = record.dto.labels.filter((label) => label.toLowerCase() !== key);
      if (filtered.length !== record.dto.labels.length) {
        record.dto.labels = filtered;
        changed = true;
      }
    }
    void canonical;
    if (changed) {
      this.broadcast();
    }
    return canonical !== undefined;
  }

  private setQueueOrder(order: string[]): null {
    const parsed: string[] = [];
    for (const raw of order) {
      parsed.push(this.parseHash(raw));
    }
    const expected = new Set(this.order);
    const seen = new Set<string>();
    for (const hash of parsed) {
      if (!expected.has(hash) || seen.has(hash)) {
        fail("queue_order", "mismatch");
      }
      seen.add(hash);
    }
    if (parsed.length !== this.order.length) {
      fail("queue_order", "mismatch");
    }
    this.order = parsed;
    this.syncPositions();
    this.broadcast();
    return null;
  }

  // --- Details ------------------------------------------------------------

  private peers(record: MockTorrentRecord): PeerDto_Serialize[] {
    const dto = record.dto;
    if (dto.state !== "downloading" && dto.state !== "seeding") {
      return [];
    }
    const numeric = Number.parseInt(dto.infoHash.slice(0, 6), 16);
    const piecesTotal = Math.max(1, Math.ceil(dto.totalBytes / record.pieceLength));
    const piecesHave = Math.min(piecesTotal, Math.round(((dto.progress ?? 0) / 100) * piecesTotal));
    return [
      {
        address: `198.51.100.${(numeric % 200) + 10}:${40_000 + (numeric % 1000)}`,
        clientName: "Swarm 0.1.0",
        connection: "tcp",
        state: "live",
        downloadedBytes: Math.floor(dto.downloadedBytes / 4),
        uploadedBytes: Math.floor(dto.uploadedBytes / 2),
        errors: 0,
        incoming: false,
        seeder: true,
        piecesHave: piecesTotal,
        piecesTotal,
        amChoking: false,
        amInterested: true,
        peerChoking: false,
        peerInterested: true,
        downloadSpeedBps: Math.floor(dto.downloadSpeedBps * 0.6),
        uploadSpeedBps: Math.floor(dto.uploadSpeedBps * 0.4),
      },
      {
        address: `203.0.113.${(numeric % 200) + 10}:${50_000 + (numeric % 1000)}`,
        clientName: "libtorrent 2.0",
        connection: "utp",
        state: "live",
        downloadedBytes: Math.floor(dto.downloadedBytes / 6),
        uploadedBytes: Math.floor(dto.uploadedBytes / 3),
        errors: numeric % 2,
        incoming: true,
        seeder: false,
        piecesHave,
        piecesTotal,
        amChoking: true,
        amInterested: true,
        peerChoking: numeric % 2 === 1,
        peerInterested: false,
        downloadSpeedBps: Math.floor(dto.downloadSpeedBps * 0.4),
        uploadSpeedBps: Math.floor(dto.uploadSpeedBps * 0.6),
      },
    ];
  }

  private pieceMap(record: MockTorrentRecord): PieceMapDto {
    const dto = record.dto;
    const pieceLength = record.pieceLength;
    const totalPieces = Math.max(1, Math.ceil(dto.totalBytes / pieceLength));
    let haveCount = 0;
    if (dto.state === "seeding" || dto.state === "checking") {
      haveCount = totalPieces;
    } else if (dto.state === "downloading") {
      haveCount = Math.min(totalPieces, Math.floor(((dto.progress ?? 0) / 100) * totalPieces));
    }
    const pieces = Array.from({ length: totalPieces }, (_unused, index) =>
      index < haveCount ? 1 : 0,
    );
    const running = dto.state === "downloading" || dto.state === "seeding";
    const numeric = Number.parseInt(dto.infoHash.slice(0, 6), 16);
    const availability = pieces.map((_piece, index) => {
      if (!running) {
        return 0;
      }
      return (index + numeric) % 3;
    });
    return { pieceLength, totalPieces, haveCount, pieces, availability };
  }

  private trackerStatuses(record: MockTorrentRecord): TrackerStatusDto_Serialize[] {
    const proxy = this.settings.network.proxyUrl;
    const now = Date.now();
    return record.trackers.map((url) => {
      if (url.startsWith("udp:") && proxy !== null) {
        return {
          url,
          state: "disabled",
          message: "disabled_for_proxy",
          updatedAtMs: now,
        };
      }
      if (url.includes("invalid")) {
        return {
          url,
          state: "error",
          message: "dns_lookup_failed",
          updatedAtMs: now,
        };
      }
      return { url, state: "working", message: null, updatedAtMs: now };
    });
  }

  private speedHistory(record: MockTorrentRecord): SpeedPointDto[] {
    const dto = record.dto;
    const now = Date.now();
    const count = 30;
    const points: SpeedPointDto[] = [];
    for (let index = 0; index < count; index += 1) {
      const phase = Math.sin((index / (count - 1)) * Math.PI);
      const wave = 0.55 + 0.45 * phase;
      points.push({
        atMs: now - (count - 1 - index) * 2000,
        downloadBps: Math.round(dto.downloadSpeedBps * wave),
        uploadBps: Math.round(dto.uploadSpeedBps * (1.1 - wave * 0.4)),
      });
    }
    return points;
  }

  private details(rawHash: string): TorrentDetailsDto_Serialize {
    const record = this.record(rawHash);
    return {
      torrent: cloneJson(record.dto),
      files: cloneJson(record.files),
      trackers: [...record.trackers],
      trackerStatuses: this.trackerStatuses(record),
      peers: this.peers(record),
      pieceMap: this.pieceMap(record),
      speedHistory: this.speedHistory(record),
    };
  }

  // --- Create torrent -----------------------------------------------------

  private createTorrent(request: CreateTorrentRequestDto_Deserialize): CreatedTorrentDto {
    const path = (request.path ?? "").trim();
    if (path.length === 0 || !isAbsolutePath(path) || hasParentSegment(path)) {
      fail("path", "invalid_root");
    }
    const outputPath = (request.outputPath ?? "").trim();
    if (outputPath.length === 0 || !isAbsolutePath(outputPath) || hasParentSegment(outputPath)) {
      fail("output_path", "invalid_root");
    }
    const trackers = validateTrackerList(request.trackers);
    const pieceLength = request.pieceLength ?? null;
    if (pieceLength !== null) {
      if (
        !Number.isInteger(pieceLength) ||
        pieceLength < MIN_PIECE_LENGTH ||
        pieceLength > MAX_PIECE_LENGTH ||
        (pieceLength & (pieceLength - 1)) !== 0
      ) {
        fail("piece_length", "out_of_range");
      }
    }
    const requestedName = (request.name ?? "").trim();
    const leaf = baseName(path);
    const name = requestedName.length > 0 ? requestedName : leaf.length > 0 ? leaf : "torrent";
    const isFile = /\.[A-Za-z0-9]{1,8}$/u.test(leaf);
    const isPrivate = request.private === true;
    this.createdCounter += 1;
    const infoHash = hashFromText(
      `${path}|${name}|${trackers.join(",")}|${isPrivate ? "private" : "public"}|${this.createdCounter}`,
    );
    const numeric = Number.parseInt(infoHash.slice(0, 6), 16);
    const totalBytes = (64 + (numeric % 192) + 1) * MIB;
    let files: MockFileSeed[];
    if (isFile) {
      files = [{ path: name, length: totalBytes }];
    } else {
      const first = Math.floor(totalBytes * 0.5);
      const second = Math.floor(totalBytes * 0.45);
      files = [
        { path: `${name}/part-1.bin`, length: first },
        { path: `${name}/part-2.bin`, length: second },
        { path: `${name}/README.txt`, length: totalBytes - first - second },
      ];
    }
    const seed: MockTorrentSeed = {
      infoHash,
      name,
      totalBytes,
      trackers,
      files,
      private: isPrivate,
    };
    const magnetParams = [`xt=urn:btih:${infoHash}`, `dn=${encodeURIComponent(name)}`];
    for (const tracker of trackers) {
      magnetParams.push(`tr=${encodeURIComponent(tracker)}`);
    }
    return {
      infoHash,
      name,
      totalBytes,
      fileCount: files.length,
      outputPath,
      bytes: encodeMockTorrentBytes(seed),
      magnet: `magnet:?${magnetParams.join("&")}`,
    };
  }

  // --- Settings -----------------------------------------------------------

  private setQueue(raw: unknown): SettingsDto_Serialize {
    const limits = raw as { maxActiveDownloads?: unknown; maxActiveSeeds?: unknown } | undefined;
    const downloads = Number(limits?.maxActiveDownloads);
    const seeds = Number(limits?.maxActiveSeeds);
    if (!Number.isInteger(downloads) || downloads < 1) {
      fail("max_active_downloads", downloads < 0 ? "out_of_range" : "zero");
    }
    if (!Number.isInteger(seeds) || seeds < 1) {
      fail("max_active_seeds", seeds < 0 ? "out_of_range" : "zero");
    }
    this.settings.queue = { maxActiveDownloads: downloads, maxActiveSeeds: seeds };
    return cloneJson(this.settings);
  }

  private setSpeed(speed: SpeedSettingsDto): SettingsDto_Serialize {
    const days = speed.schedule.days;
    if (!Number.isInteger(days) || days < 0 || days > 127) {
      fail("days", "invalid");
    }
    if (
      !Number.isInteger(speed.schedule.startMinute) ||
      speed.schedule.startMinute < 0 ||
      speed.schedule.startMinute >= 1440
    ) {
      fail("start_minute", "out_of_range");
    }
    if (
      !Number.isInteger(speed.schedule.endMinute) ||
      speed.schedule.endMinute < 0 ||
      speed.schedule.endMinute >= 1440
    ) {
      fail("end_minute", "out_of_range");
    }
    if (speed.schedule.enabled && days === 0) {
      fail("days", "empty");
    }
    validateSpeedLimits(speed.normal, "download_bps", "upload_bps");
    // The core reports the same field names for both limit sets; keep the
    // first failing field so inline errors land on a visible input.
    validateSpeedLimits(speed.alternate, "download_bps", "upload_bps");
    for (const value of [
      speed.normal.downloadBps,
      speed.normal.uploadBps,
      speed.alternate.downloadBps,
      speed.alternate.uploadBps,
    ]) {
      if (!Number.isInteger(value) || value < 0 || value > MAX_RATE_BPS) {
        fail("download_bps", "out_of_range");
      }
    }
    this.settings.speed = cloneJson(speed);
    return cloneJson(this.settings);
  }

  private setSeeding(goal: SeedGoalDto_Deserialize): SettingsDto_Serialize {
    this.settings.seeding = validateSeedGoal(goal);
    return cloneJson(this.settings);
  }

  private setCompletion(actions: CompletionActionsDto_Deserialize): SettingsDto_Serialize {
    const program = actions.runProgram ?? null;
    if (program !== null) {
      if (program.program.trim().length === 0) {
        fail("program", "empty");
      }
    }
    this.settings.completion = {
      notify: actions.notify,
      openFolder: actions.openFolder,
      runProgram:
        program === null ? null : { program: program.program.trim(), args: [...program.args] },
    };
    return cloneJson(this.settings);
  }

  private setNetwork(network: NetworkSettingsDto_Deserialize): SettingsDto_Serialize {
    if (network.listenMode !== "tcpAndUtp" && network.listenMode !== "tcpOnly") {
      fail("listen_mode", "invalid");
    }
    let listenPort: number | null = null;
    if (network.listenPort !== null && network.listenPort !== undefined) {
      const port = network.listenPort;
      if (!Number.isInteger(port) || port < 0) {
        fail("listen_port", "out_of_range");
      }
      if (port === 0) {
        fail("listen_port", "zero");
      }
      if (port > 65_535) {
        fail("listen_port", "out_of_range");
      }
      listenPort = port;
    }
    const proxyUrl = (network.proxyUrl ?? "").trim();
    if (proxyUrl.length > 0) {
      validateProxyUrl(proxyUrl);
    }
    const bindDeviceName = (network.bindDeviceName ?? "").trim();
    if (bindDeviceName.length > 0) {
      validateInterfaceName(bindDeviceName);
    }
    if (network.killSwitch && bindDeviceName.length === 0) {
      fail("kill_switch", "interface_required");
    }
    this.settings.network = {
      listenPort,
      listenMode: network.listenMode,
      enableDht: network.enableDht,
      enableTrackers: network.enableTrackers,
      enableLocalDiscovery: network.enableLocalDiscovery,
      enableUpnp: network.enableUpnp,
      proxyUrl: proxyUrl.length > 0 ? proxyUrl : null,
      bindDeviceName: bindDeviceName.length > 0 ? bindDeviceName : null,
      killSwitch: network.killSwitch,
    };
    return cloneJson(this.settings);
  }

  private setPaths(paths: PathsSettingsDto_Deserialize): SettingsDto_Serialize {
    const root = (paths.downloadRoot ?? "").trim();
    if (root.length > 0) {
      validateDirectoryPath(root, "download_root");
    }
    this.settings.paths = { downloadRoot: root.length > 0 ? root : null };
    return cloneJson(this.settings);
  }

  private setUi(ui: UiSettingsDto): SettingsDto_Serialize {
    if (ui.theme !== "light" && ui.theme !== "dark" && ui.theme !== "amoled") {
      fail("theme", "invalid");
    }
    if (ui.density !== "comfortable" && ui.density !== "compact") {
      fail("density", "invalid");
    }
    if (ui.direction !== "ltr" && ui.direction !== "rtl") {
      fail("direction", "invalid");
    }
    this.settings.ui = { theme: ui.theme, density: ui.density, direction: ui.direction };
    return cloneJson(this.settings);
  }

  private setAdvanced(advanced: {
    maxPendingIncomingHandshakeChecks: number;
  }): SettingsDto_Serialize {
    const value = advanced.maxPendingIncomingHandshakeChecks;
    if (!Number.isInteger(value) || value < MAX_PENDING_MIN || value > MAX_PENDING_MAX) {
      fail("max_pending_incoming_handshake_checks", "out_of_range");
    }
    this.settings.advanced = { maxPendingIncomingHandshakeChecks: value };
    return cloneJson(this.settings);
  }

  private setWatch(watch: WatchSettingsDto_Deserialize): SettingsDto_Serialize {
    const folder = (watch.folder ?? "").trim();
    const output = (watch.outputFolder ?? "").trim();
    if (watch.enabled && folder.length === 0) {
      fail("watch_folder", "empty");
    }
    if (folder.length > 0) {
      validateDirectoryPath(folder, "watch_folder");
    }
    if (output.length > 0) {
      validateDirectoryPath(output, "watch_output_folder");
    }
    this.settings.watch = {
      enabled: watch.enabled,
      folder: folder.length > 0 ? folder : null,
      outputFolder: output.length > 0 ? output : null,
    };
    return cloneJson(this.settings);
  }

  // --- Stats and simulation ----------------------------------------------

  private coreStats(): GlobalStatsDto {
    const rows = this.listDtos();
    if (this.globalHistory.length === 0) {
      this.pushGlobalStatsPoint(rows);
    }
    let downloading = 0;
    let seeding = 0;
    let paused = 0;
    let queued = 0;
    let downloadBps = 0;
    let uploadBps = 0;
    let downloadedBytes = 0;
    let uploadedBytes = 0;
    for (const row of rows) {
      if (row.state === "downloading") {
        downloading += 1;
      } else if (row.state === "seeding") {
        seeding += 1;
      } else if (row.state === "paused") {
        paused += 1;
      } else if (row.state === "queued") {
        queued += 1;
      }
      downloadBps += row.downloadSpeedBps;
      uploadBps += row.uploadSpeedBps;
      downloadedBytes += row.downloadedBytes;
      uploadedBytes += row.uploadedBytes;
    }
    return {
      downloadBps,
      uploadBps,
      downloadedBytes,
      uploadedBytes,
      torrentCount: rows.length,
      downloading,
      seeding,
      paused,
      queued,
      history: cloneJson(this.globalHistory),
    };
  }

  private pushGlobalStatsPoint(rows: TorrentDto_Serialize[]): void {
    let downloadBps = 0;
    let uploadBps = 0;
    for (const row of rows) {
      downloadBps += row.downloadSpeedBps;
      uploadBps += row.uploadSpeedBps;
    }
    this.globalHistory.push({ atMs: Date.now(), downloadBps, uploadBps });
    if (this.globalHistory.length > HISTORY_LIMIT) {
      this.globalHistory.splice(0, this.globalHistory.length - HISTORY_LIMIT);
    }
  }

  private seedSynthetic(count: number): void {
    const random = seedRandom(0x5ea5_2026);
    const baseTime = Date.now();
    for (let index = 0; index < count; index += 1) {
      const roll = random();
      const state =
        roll < 0.35
          ? "downloading"
          : roll < 0.65
            ? "seeding"
            : roll < 0.85
              ? "paused"
              : roll < 0.95
                ? "queued"
                : "failed";
      const infoHash = `${hashChunk(index + 1)}${hashChunk(fnvaMix(index))}`.slice(0, 40);
      const base = LEGAL_SAMPLE_NAMES[index % LEGAL_SAMPLE_NAMES.length] ?? "sample.bin";
      const name = `${base} (${index + 1})`;
      const totalBytes = Math.floor(128 + random() * 7_808) * MIB;
      const fraction =
        state === "seeding" ? 1 : state === "failed" ? random() * 0.4 : 0.05 + random() * 0.85;
      const progressBytes = Math.min(totalBytes, Math.floor(totalBytes * fraction));
      const downloading = state === "downloading";
      const seeding = state === "seeding";
      const speedBase = Math.floor((0.4 + random() * 4.2) * MIB);
      const downloadSpeedBps = downloading ? speedBase : 0;
      const uploadSpeedBps = downloading || seeding ? Math.floor((32 + random() * 320) * KIB) : 0;
      const downloadedBytes = seeding
        ? Math.floor(progressBytes * (1 + random() * 0.4))
        : progressBytes;
      const uploadedBytes = seeding
        ? Math.floor(downloadedBytes * (0.1 + random() * 2.4))
        : Math.floor(downloadedBytes * random() * 0.2);
      const labelPool = ["linux", "iso", "movies", "archive", "favorites"];
      const labels: string[] = [];
      if (random() < 0.35) {
        const label = labelPool[index % labelPool.length] ?? "linux";
        labels.push(label);
      }
      if (random() < 0.12) {
        labels.push("archive");
      }
      const uniqueLabels = [...new Set(labels)].sort(compareLabels);
      const dto: TorrentDto_Serialize = {
        infoHash,
        name,
        outputFolder: DEFAULT_DOWNLOAD_ROOT,
        queuePosition: index,
        state,
        forceStart: false,
        totalBytes,
        progressBytes,
        downloadedBytes,
        uploadedBytes,
        downloadSpeedBps,
        uploadSpeedBps,
        finished: seeding || fraction >= 1,
        progress: totalBytes > 0 ? (progressBytes / totalBytes) * 100 : 0,
        ratio: downloadedBytes > 0 ? uploadedBytes / downloadedBytes : 0,
        etaSeconds:
          downloading && downloadSpeedBps > 0
            ? Math.ceil((totalBytes - progressBytes) / downloadSpeedBps)
            : null,
        seedGoal: cloneJson(this.settings.seeding),
        seedGoalReached: false,
        labels: uniqueLabels,
        addedAtMs: baseTime - index * 60_000,
        rateLimits: null,
      };
      const files: TorrentFileDto[] = [
        { index: 0, path: name, length: totalBytes, selected: true, priority: "normal" },
      ];
      const record: MockTorrentRecord = {
        dto,
        files,
        trackers: ["udp://tracker.example.org:6969/announce"],
        pieceLength: MIB,
        synthetic: true,
        speedBase,
      };
      this.torrents.set(infoHash, record);
      this.order.push(infoHash);
      for (const label of uniqueLabels) {
        this.canonicalLabel(label);
      }
    }
    this.syncPositions();
  }

  private ensureTicker(): void {
    if (this.ticker !== null) {
      return;
    }
    this.ticker = setInterval(() => {
      this.tick();
    }, TICK_MS);
  }

  private tick(): void {
    this.tickCount += 1;
    let changed = false;
    const syntheticHashes =
      this.syntheticCount > 0
        ? this.order.filter((hash) => this.torrents.get(hash)?.synthetic === true)
        : [];
    if (syntheticHashes.length > 0) {
      const start = (this.tickCount * SYNTHETIC_STEP) % syntheticHashes.length;
      for (let offset = 0; offset < Math.min(SYNTHETIC_STEP, syntheticHashes.length); offset += 1) {
        const hash = syntheticHashes[(start + offset) % syntheticHashes.length];
        if (hash === undefined) {
          continue;
        }
        const record = this.torrents.get(hash);
        if (record === undefined) {
          continue;
        }
        const dto = record.dto;
        if (dto.state === "downloading") {
          const wave = 0.7 + ((this.tickCount + offset) % 7) * 0.08;
          dto.downloadSpeedBps = Math.round(record.speedBase * wave);
          dto.uploadSpeedBps = Math.round(dto.uploadSpeedBps * 0.9 + 32 * KIB * 0.1);
          const advanced = Math.min(dto.totalBytes - dto.progressBytes, dto.downloadSpeedBps);
          dto.progressBytes += advanced;
          dto.downloadedBytes += advanced;
          dto.uploadedBytes += dto.uploadSpeedBps;
          if (dto.progressBytes >= dto.totalBytes) {
            dto.state = "seeding";
            dto.downloadSpeedBps = 0;
          }
          this.refreshDerived(record);
          changed = true;
        } else if (dto.state === "seeding") {
          dto.uploadSpeedBps = Math.round((96 + ((this.tickCount + offset) % 9) * 24) * KIB);
          dto.uploadedBytes += dto.uploadSpeedBps;
          this.refreshDerived(record);
          changed = true;
        }
      }
    }
    for (const record of this.torrents.values()) {
      if (record.synthetic) {
        continue;
      }
      const dto = record.dto;
      if (dto.state === "checking") {
        if (this.tickCount < (this.recheckUntilTick.get(dto.infoHash) ?? 0)) {
          continue;
        }
        const complete = dto.totalBytes > 0 && dto.progressBytes >= dto.totalBytes;
        dto.state = complete ? "seeding" : "downloading";
        dto.downloadSpeedBps = complete ? 0 : record.speedBase;
        dto.uploadSpeedBps = complete ? 128 * KIB : 64 * KIB;
        this.recheckUntilTick.delete(dto.infoHash);
        this.refreshDerived(record);
        changed = true;
      } else if (dto.state === "downloading") {
        const advanced = Math.min(
          Math.max(0, dto.totalBytes - dto.progressBytes),
          dto.downloadSpeedBps,
        );
        dto.progressBytes += advanced;
        dto.downloadedBytes += advanced;
        dto.uploadedBytes += dto.uploadSpeedBps;
        if (dto.progressBytes >= dto.totalBytes) {
          dto.state = "seeding";
          dto.downloadSpeedBps = 0;
          dto.uploadSpeedBps = 128 * KIB;
        }
        this.refreshDerived(record);
        changed = true;
      } else if (dto.state === "seeding") {
        dto.uploadedBytes += dto.uploadSpeedBps;
        this.refreshDerived(record);
        changed = true;
      }
    }
    if (changed) {
      this.broadcast();
    }
    this.pushGlobalStatsPoint(this.listDtos());
  }
}

function fnvaMix(index: number): number {
  return Math.imul(index + 1, 0x9e3779b1) >>> 0;
}

/** Installs the browser mock for every command the UI may invoke. */
export function installMockIpc(): void {
  const backend = new MockBackend();
  mockIPC((cmd, payload) => backend.dispatch(cmd, payload));
}
