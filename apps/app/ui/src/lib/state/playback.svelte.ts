// Playback store: owns the playback stream subscription, the active session
// snapshot, and command intents for opening, controlling, reporting, and
// handing off playback to an external player.
//
// Rust owns the session state machine and persistence. This store validates
// the stream envelope and snapshot shapes, enforces contiguous sequence
// numbers, reconnects on protocol violations, and folds command responses so
// the UI reflects actions without waiting for a coalesced event.

import {
  IPC_PROTOCOL_VERSION,
  playbackClose,
  playbackControl,
  playbackExternal,
  playbackOpen,
  playbackPlaylist,
  playbackReport,
  playbackSurface,
  subscribePlayback,
  toAppError,
  type AppError,
  type ExternalHandoffDto,
  type PlaybackAvailabilityDto,
  type PlaybackControlDto_Deserialize,
  type PlaybackErrorDto,
  type PlaybackExternalSource,
  type PlaybackPlaylistEntryDto,
  type PlaybackProgressDto,
  type PlaybackReportDto_Deserialize,
  type PlaybackSnapshotDto_Serialize,
  type PlaybackSubtitleDto_Serialize,
  type PlaybackSubscription,
  type PlaybackSurfaceRectDto,
  type PlaybackTrackDto_Serialize,
} from "#lib/ipc/index.ts";
import { errorToasts } from "./errors.svelte.ts";

/** Injectable IPC surface for {@link PlaybackStore}. */
export interface PlaybackApi {
  subscribePlayback: (onEnvelope: (envelope: unknown) => void) => Promise<PlaybackSubscription>;
  playbackPlaylist: (infoHash: string) => Promise<PlaybackPlaylistEntryDto[]>;
  playbackOpen: (
    infoHash: string,
    fileIndex: number,
    autoplay: boolean,
  ) => Promise<PlaybackSnapshotDto_Serialize>;
  playbackClose: () => Promise<void>;
  playbackControl: (
    control: PlaybackControlDto_Deserialize,
  ) => Promise<PlaybackSnapshotDto_Serialize>;
  playbackReport: (
    report: PlaybackReportDto_Deserialize,
  ) => Promise<PlaybackSnapshotDto_Serialize | null>;
  playbackExternal: (
    infoHash: string,
    fileIndex: number,
    source: PlaybackExternalSource,
  ) => Promise<ExternalHandoffDto>;
  playbackSurface: (rect: PlaybackSurfaceRectDto | null) => Promise<void>;
}

/** Construction options for {@link PlaybackStore}. */
export interface PlaybackStoreOptions {
  /** Partial command overrides merged over the real IPC wrappers. */
  readonly api?: Partial<PlaybackApi>;
  /** Shorthand override for {@link PlaybackApi.subscribePlayback}. */
  readonly subscribe?: PlaybackApi["subscribePlayback"];
  /** Receives normalized command failures; defaults to error toasts. */
  readonly reportError?: (error: AppError) => void;
  /** Delay before re-subscribing after a rejected envelope. */
  readonly reconnectDelayMs?: number;
}

const DEFAULT_RECONNECT_DELAY_MS = 1000;

const INVALID = Symbol("invalid");
type Parsed<T> = T | typeof INVALID;

type UnknownRecord = Record<string, unknown>;

function isRecord(value: unknown): value is UnknownRecord {
  return typeof value === "object" && value !== null && !Array.isArray(value);
}

function isFiniteNumber(value: unknown): value is number {
  return typeof value === "number" && Number.isFinite(value);
}

function isNonNegativeNumber(value: unknown): value is number {
  return isFiniteNumber(value) && value >= 0;
}

function isInteger(value: unknown): value is number {
  return isFiniteNumber(value) && Number.isInteger(value);
}

function parseErrorDto(value: unknown): Parsed<PlaybackErrorDto | null> {
  if (value === null) {
    return null;
  }
  if (!isRecord(value)) {
    return INVALID;
  }
  if (typeof value.code !== "string" || typeof value.unsupported !== "boolean") {
    return INVALID;
  }
  return { code: value.code, unsupported: value.unsupported };
}

function parseAvailability(value: unknown): Parsed<PlaybackAvailabilityDto> {
  if (!isRecord(value)) {
    return INVALID;
  }
  const { fileBytes, presentBytes, complete, pieceLengthBytes, positionByte, positionPresent } =
    value;
  if (
    !isNonNegativeNumber(fileBytes) ||
    !isNonNegativeNumber(presentBytes) ||
    typeof complete !== "boolean" ||
    !isNonNegativeNumber(pieceLengthBytes) ||
    !isNonNegativeNumber(positionByte) ||
    typeof positionPresent !== "boolean"
  ) {
    return INVALID;
  }
  return {
    fileBytes,
    presentBytes,
    complete,
    pieceLengthBytes,
    positionByte,
    positionPresent,
  };
}

function parseTrack(value: unknown): Parsed<PlaybackTrackDto_Serialize> {
  if (!isRecord(value)) {
    return INVALID;
  }
  const { id, kind, label, language, codec, selected, supported } = value;
  if (
    typeof id !== "string" ||
    typeof kind !== "string" ||
    typeof label !== "string" ||
    (language !== null && typeof language !== "string") ||
    (codec !== null && typeof codec !== "string") ||
    typeof selected !== "boolean" ||
    typeof supported !== "boolean"
  ) {
    return INVALID;
  }
  return { id, kind, label, language, codec, selected, supported };
}

function parseSubtitle(value: unknown): Parsed<PlaybackSubtitleDto_Serialize> {
  if (!isRecord(value)) {
    return INVALID;
  }
  const { id, label, language, url, selected } = value;
  if (
    typeof id !== "string" ||
    typeof label !== "string" ||
    (language !== null && typeof language !== "string") ||
    typeof url !== "string" ||
    typeof selected !== "boolean"
  ) {
    return INVALID;
  }
  return { id, label, language, url, selected };
}

function parsePlaylistEntry(value: unknown): Parsed<PlaybackPlaylistEntryDto> {
  if (!isRecord(value)) {
    return INVALID;
  }
  const {
    infoHash,
    fileIndex,
    title,
    path,
    lengthBytes,
    selected,
    positionMs,
    durationMs,
    watched,
    resumePositionMs,
  } = value;
  if (
    typeof infoHash !== "string" ||
    !isInteger(fileIndex) ||
    fileIndex < 0 ||
    typeof title !== "string" ||
    typeof path !== "string" ||
    !isNonNegativeNumber(lengthBytes) ||
    typeof selected !== "boolean" ||
    !isNonNegativeNumber(positionMs) ||
    !isNonNegativeNumber(durationMs) ||
    typeof watched !== "boolean" ||
    !isNonNegativeNumber(resumePositionMs)
  ) {
    return INVALID;
  }
  return {
    infoHash,
    fileIndex,
    title,
    path,
    lengthBytes,
    selected,
    positionMs,
    durationMs,
    watched,
    resumePositionMs,
  };
}

function parseArray<T>(value: unknown, parseItem: (item: unknown) => Parsed<T>): Parsed<T[]> {
  if (!Array.isArray(value)) {
    return INVALID;
  }
  const items: T[] = [];
  for (const item of value) {
    const parsed = parseItem(item);
    if (parsed === INVALID) {
      return INVALID;
    }
    items.push(parsed);
  }
  return items;
}

function parseSnapshot(value: unknown): Parsed<PlaybackSnapshotDto_Serialize> {
  if (!isRecord(value)) {
    return INVALID;
  }
  const {
    infoHash,
    fileIndex,
    title,
    path,
    streamUrl,
    contentType,
    backend,
    status,
    positionMs,
    durationMs,
    resumePositionMs,
    seekGeneration,
    autoplay,
    tracks,
    subtitles,
    playlist,
    error,
    watched,
    availability,
  } = value;
  if (
    typeof infoHash !== "string" ||
    !isInteger(fileIndex) ||
    fileIndex < 0 ||
    typeof title !== "string" ||
    typeof path !== "string" ||
    typeof streamUrl !== "string" ||
    typeof contentType !== "string" ||
    typeof backend !== "string" ||
    typeof status !== "string" ||
    !isNonNegativeNumber(positionMs) ||
    !isNonNegativeNumber(durationMs) ||
    !isNonNegativeNumber(resumePositionMs) ||
    !isInteger(seekGeneration) ||
    seekGeneration < 0 ||
    typeof autoplay !== "boolean" ||
    typeof watched !== "boolean"
  ) {
    return INVALID;
  }
  const parsedTracks = parseArray(tracks, parseTrack);
  if (parsedTracks === INVALID) {
    return INVALID;
  }
  const parsedSubtitles = parseArray(subtitles, parseSubtitle);
  if (parsedSubtitles === INVALID) {
    return INVALID;
  }
  const parsedPlaylist = parseArray(playlist, parsePlaylistEntry);
  if (parsedPlaylist === INVALID) {
    return INVALID;
  }
  const parsedError = parseErrorDto(error);
  if (parsedError === INVALID) {
    return INVALID;
  }
  const parsedAvailability = parseAvailability(availability);
  if (parsedAvailability === INVALID) {
    return INVALID;
  }
  return {
    infoHash,
    fileIndex,
    title,
    path,
    streamUrl,
    contentType,
    backend,
    status,
    positionMs,
    durationMs,
    resumePositionMs,
    seekGeneration,
    autoplay,
    tracks: parsedTracks,
    subtitles: parsedSubtitles,
    playlist: parsedPlaylist,
    error: parsedError,
    watched,
    availability: parsedAvailability,
  };
}

function parseSnapshotOrNull(value: unknown): Parsed<PlaybackSnapshotDto_Serialize | null> {
  if (value === null) {
    return null;
  }
  return parseSnapshot(value);
}

function parseProgress(value: unknown): Parsed<PlaybackProgressDto> {
  if (!isRecord(value)) {
    return INVALID;
  }
  const {
    infoHash,
    fileIndex,
    status,
    positionMs,
    durationMs,
    availability,
    seekGeneration,
    watched,
  } = value;
  if (
    typeof infoHash !== "string" ||
    !isInteger(fileIndex) ||
    fileIndex < 0 ||
    typeof status !== "string" ||
    !isNonNegativeNumber(positionMs) ||
    !isNonNegativeNumber(durationMs) ||
    !isInteger(seekGeneration) ||
    seekGeneration < 0 ||
    typeof watched !== "boolean"
  ) {
    return INVALID;
  }
  const parsedAvailability = parseAvailability(availability);
  if (parsedAvailability === INVALID) {
    return INVALID;
  }
  return {
    infoHash,
    fileIndex,
    status,
    positionMs,
    durationMs,
    availability: parsedAvailability,
    seekGeneration,
    watched,
  };
}

type ParsedEnvelope =
  | {
      readonly seq: number;
      readonly kind: "snapshot";
      readonly snapshot: PlaybackSnapshotDto_Serialize | null;
    }
  | {
      readonly seq: number;
      readonly kind: "changed";
      readonly snapshot: PlaybackSnapshotDto_Serialize | null;
    }
  | { readonly seq: number; readonly kind: "progress"; readonly progress: PlaybackProgressDto };

function parseEnvelope(value: unknown): ParsedEnvelope | null {
  if (!isRecord(value)) {
    return null;
  }
  const { protocolVersion, seq, payload } = value;
  if (protocolVersion !== IPC_PROTOCOL_VERSION || !isInteger(seq) || seq < 1) {
    return null;
  }
  if (!isRecord(payload)) {
    return null;
  }
  if (payload.type === "snapshot" || payload.type === "changed") {
    const snapshot = parseSnapshotOrNull(payload.snapshot);
    if (snapshot === INVALID) {
      return null;
    }
    if (payload.type === "changed" && !isFiniteNumber(payload.atMs)) {
      return null;
    }
    return { seq, kind: payload.type, snapshot };
  }
  if (payload.type === "progress") {
    if (!isFiniteNumber(payload.atMs)) {
      return null;
    }
    const progress = parseProgress(payload.progress);
    if (progress === INVALID) {
      return null;
    }
    return { seq, kind: "progress", progress };
  }
  return null;
}

const defaultApi: PlaybackApi = {
  subscribePlayback,
  playbackPlaylist,
  playbackOpen,
  playbackClose,
  playbackControl,
  playbackReport,
  playbackExternal,
  playbackSurface,
};

/** Playback projection and command surface. */
export class PlaybackStore {
  /** Active playback snapshot; null when no session is active. */
  snapshot = $state<PlaybackSnapshotDto_Serialize | null>(null);
  /** True after the stream rejected an envelope and while reconnecting. */
  stale = $state(false);

  readonly #api: PlaybackApi;
  readonly #reportError: (error: AppError) => void;
  readonly #reconnectDelayMs: number;

  #subscription: PlaybackSubscription | null = null;
  #reconnectTimer: ReturnType<typeof setTimeout> | null = null;
  #lastSeq = 0;
  #generation = 0;
  #connection = 0;
  #started = false;
  #reconnecting = false;

  constructor(options: PlaybackStoreOptions = {}) {
    this.#api = {
      ...defaultApi,
      ...options.api,
      ...(options.subscribe === undefined ? {} : { subscribePlayback: options.subscribe }),
    };
    this.#reportError = options.reportError ?? ((error) => errorToasts.pushAppError(error));
    this.#reconnectDelayMs = options.reconnectDelayMs ?? DEFAULT_RECONNECT_DELAY_MS;
  }

  /** Subscribes to the playback stream. */
  async start(): Promise<void> {
    if (this.#started) {
      return;
    }
    this.#started = true;
    this.#generation += 1;
    await this.connect(this.#generation);
  }

  /** Closes the stream and clears the projection. */
  stop(): void {
    this.#started = false;
    this.#generation += 1;
    this.#connection += 1;
    this.#subscription?.close();
    this.#subscription = null;
    if (this.#reconnectTimer !== null) {
      clearTimeout(this.#reconnectTimer);
      this.#reconnectTimer = null;
    }
    this.#reconnecting = false;
    this.#lastSeq = 0;
    this.snapshot = null;
    this.stale = false;
  }

  private async connect(generation: number): Promise<void> {
    const connection = ++this.#connection;
    try {
      const subscription = await this.#api.subscribePlayback((envelope) => {
        this.handleEnvelope(generation, connection, envelope);
      });
      if (generation !== this.#generation || !this.#started || connection !== this.#connection) {
        subscription.close();
        return;
      }
      this.#subscription?.close();
      this.#subscription = subscription;
      this.#reconnecting = false;
      // The shell sends the same snapshot on the channel at seq 1. Applying
      // the returned copy early must not advance the sequence tracker.
      if (this.#lastSeq === 0) {
        const initial = parseSnapshotOrNull(subscription.snapshot);
        if (initial !== INVALID) {
          this.snapshot = initial;
        }
      }
    } catch (error) {
      if (generation === this.#generation && this.#started && connection === this.#connection) {
        this.#reportError(toAppError(error));
      }
    }
  }

  private handleEnvelope(generation: number, connection: number, envelope: unknown): void {
    if (generation !== this.#generation || connection !== this.#connection || !this.#started) {
      return;
    }
    const parsed = parseEnvelope(envelope);
    if (parsed === null) {
      this.rejectEnvelope(generation, connection);
      return;
    }
    if (this.#lastSeq === 0) {
      if (parsed.kind !== "snapshot" || parsed.seq !== 1) {
        this.rejectEnvelope(generation, connection);
        return;
      }
    } else if (parsed.kind === "snapshot" || parsed.seq !== this.#lastSeq + 1) {
      this.rejectEnvelope(generation, connection);
      return;
    }
    this.#lastSeq = parsed.seq;
    if (parsed.kind === "progress") {
      this.mergeProgress(parsed.progress);
      return;
    }
    this.snapshot = parsed.snapshot;
    this.stale = false;
  }

  private mergeProgress(progress: PlaybackProgressDto): void {
    const current = this.snapshot;
    if (
      current === null ||
      current.infoHash !== progress.infoHash ||
      current.fileIndex !== progress.fileIndex ||
      current.seekGeneration !== progress.seekGeneration
    ) {
      return;
    }
    this.snapshot = {
      ...current,
      status: progress.status,
      positionMs: progress.positionMs,
      durationMs: progress.durationMs,
      availability: progress.availability,
      watched: progress.watched,
    };
  }

  private rejectEnvelope(generation: number, connection: number): void {
    if (generation !== this.#generation || connection !== this.#connection || !this.#started) {
      return;
    }
    this.stale = true;
    this.#lastSeq = 0;
    this.#subscription?.close();
    this.#subscription = null;
    this.scheduleReconnect(generation);
  }

  private scheduleReconnect(generation: number): void {
    if (this.#reconnecting || !this.#started || generation !== this.#generation) {
      return;
    }
    this.#reconnecting = true;
    // Invalidate every callback captured by the failed connection.
    this.#connection += 1;
    if (this.#reconnectTimer !== null) {
      clearTimeout(this.#reconnectTimer);
    }
    this.#reconnectTimer = setTimeout(() => {
      this.#reconnectTimer = null;
      this.#reconnecting = false;
      if (this.#started && generation === this.#generation) {
        void this.connect(generation);
      }
    }, this.#reconnectDelayMs);
  }

  /** Lists playable files for a torrent in natural episode order. */
  async playlist(infoHash: string): Promise<PlaybackPlaylistEntryDto[] | null> {
    try {
      return await this.#api.playbackPlaylist(infoHash);
    } catch (error) {
      this.#reportError(toAppError(error));
      return null;
    }
  }

  /** Opens a playback session and folds the resulting snapshot. */
  async open(
    infoHash: string,
    fileIndex: number,
    autoplay: boolean,
  ): Promise<PlaybackSnapshotDto_Serialize | null> {
    try {
      const snapshot = await this.#api.playbackOpen(infoHash, fileIndex, autoplay);
      this.snapshot = snapshot;
      return snapshot;
    } catch (error) {
      this.#reportError(toAppError(error));
      return null;
    }
  }

  /** Closes the active playback session and clears the snapshot. */
  async close(): Promise<void> {
    try {
      await this.#api.playbackClose();
      this.snapshot = null;
    } catch (error) {
      this.#reportError(toAppError(error));
    }
  }

  /** Dispatches a player control intent and folds the resulting snapshot. */
  async control(
    control: PlaybackControlDto_Deserialize,
  ): Promise<PlaybackSnapshotDto_Serialize | null> {
    try {
      const snapshot = await this.#api.playbackControl(control);
      this.snapshot = snapshot;
      return snapshot;
    } catch (error) {
      this.#reportError(toAppError(error));
      return null;
    }
  }

  /** Sends Tier 1 telemetry and folds the response when one is returned. */
  async report(
    report: PlaybackReportDto_Deserialize,
  ): Promise<PlaybackSnapshotDto_Serialize | null> {
    try {
      const snapshot = await this.#api.playbackReport(report);
      if (snapshot !== null) {
        this.snapshot = snapshot;
      }
      return snapshot;
    } catch (error) {
      this.#reportError(toAppError(error));
      return null;
    }
  }

  /** Requests an external-player handoff without closing the local session. */
  async external(
    infoHash: string,
    fileIndex: number,
    source: PlaybackExternalSource,
  ): Promise<ExternalHandoffDto | null> {
    try {
      return await this.#api.playbackExternal(infoHash, fileIndex, source);
    } catch (error) {
      this.#reportError(toAppError(error));
      return null;
    }
  }

  /**
   * Reports the native video placeholder rectangle (Windows libmpv), or `null`
   * to hide the surface. Placement is best-effort and polled while playing, so
   * failures are swallowed rather than raising repeated error toasts.
   */
  async surface(rect: PlaybackSurfaceRectDto | null): Promise<void> {
    try {
      await this.#api.playbackSurface(rect);
    } catch {
      // The backend hides the native surface when a report cannot be applied.
    }
  }
}

/** Shared playback store singleton used by the app shell and feature screens. */
export const playback = new PlaybackStore();
