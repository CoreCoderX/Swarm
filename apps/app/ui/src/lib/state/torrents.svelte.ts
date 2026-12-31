// Torrent list store: owns the core stream subscription, the snapshot + delta
// projection, session stats, labels, and the current row selection.
//
// Rust owns the truth; mutations are validated by commands and the stream
// pushes the authoritative rows back. Successful command responses are also
// folded in immediately so the UI never waits on a coalesced delta to reflect
// an action the user just took.

import {
  EMPTY_TORRENT_PROJECTION,
  applyTorrentEnvelope,
  deleteLabel as deleteLabelCommand,
  getGlobalStats,
  listLabels,
  listTorrents,
  removeTorrent,
  pauseTorrent,
  resumeTorrent,
  forceStartTorrent,
  forceRecheckTorrent,
  setQueueOrder,
  setTorrentLabels,
  resetTorrentStream,
  setCoreViewport,
  subscribeCore,
  toAppError,
  type AppError,
  type CoreSubscription,
  type GlobalStatsDto,
  type LabelDto,
  type TorrentDto_Serialize,
  type TorrentProjection,
} from "#lib/ipc/index.ts";
import { errorToasts } from "./errors.svelte.ts";

const STATS_REFRESH_MS = 2000;
const RECONNECT_DELAY_MS = 1000;
const VIEWPORT_THROTTLE_MS = 250;

/** Injectable IPC surface for {@link TorrentsStore}. */
export interface TorrentsApi {
  subscribeCore: (onEnvelope: (envelope: unknown) => void) => Promise<CoreSubscription>;
  setCoreViewport: (infoHashes: readonly string[]) => Promise<void>;
  listLabels: () => Promise<LabelDto[]>;
  deleteLabel: (name: string) => Promise<boolean>;
  listTorrents: () => Promise<TorrentDto_Serialize[]>;
  getGlobalStats: () => Promise<GlobalStatsDto>;
  removeTorrent: (infoHash: string, deleteFiles: boolean) => Promise<void>;
  pauseTorrent: (infoHash: string) => Promise<TorrentDto_Serialize>;
  resumeTorrent: (infoHash: string) => Promise<TorrentDto_Serialize>;
  forceStartTorrent: (infoHash: string) => Promise<TorrentDto_Serialize>;
  forceRecheckTorrent: (infoHash: string) => Promise<TorrentDto_Serialize>;
  setQueueOrder: (order: string[]) => Promise<void>;
  setTorrentLabels: (infoHash: string, labels: string[]) => Promise<TorrentDto_Serialize>;
}

/** Construction options for {@link TorrentsStore}. */
export interface TorrentsStoreOptions {
  /** Partial command overrides merged over the real IPC wrappers. */
  readonly api?: Partial<TorrentsApi>;
  /** Receives normalized subscription, polling, and viewport failures. */
  readonly reportError?: (error: AppError) => void;
  /** Minimum spacing between viewport reports; defaults to 250 ms. */
  readonly viewportThrottleMs?: number;
  /** Delay before re-subscribing after a rejected envelope. */
  readonly reconnectDelayMs?: number;
}

function sortRows(rows: TorrentDto_Serialize[]): TorrentDto_Serialize[] {
  return rows.sort((left, right) => left.queuePosition - right.queuePosition);
}

function normalizeViewport(hashes: readonly string[]): readonly string[] {
  // A null-prototype map avoids reactive collection allocation while the
  // effect reports viewport changes, and cannot collide with Object keys.
  const seen: Record<string, true> = Object.create(null) as Record<string, true>;
  const unique: string[] = [];
  for (const hash of hashes) {
    if (seen[hash] !== true) {
      seen[hash] = true;
      unique.push(hash);
    }
  }
  return unique;
}

function sameViewport(left: readonly string[] | null, right: readonly string[]): boolean {
  if (left === null || left.length !== right.length) {
    return false;
  }
  for (let index = 0; index < left.length; index += 1) {
    if (left[index] !== right[index]) {
      return false;
    }
  }
  return true;
}

export class TorrentsStore {
  projection = $state<TorrentProjection>(EMPTY_TORRENT_PROJECTION);
  stats = $state<GlobalStatsDto | null>(null);
  labels = $state<LabelDto[]>([]);
  selectedHash = $state<string | null>(null);
  /** Polite status text announced after completed actions. */
  status = $state("");

  private readonly api: TorrentsApi;
  private readonly reportError: (error: AppError) => void;
  private readonly viewportThrottleMs: number;
  private readonly reconnectDelayMs: number;

  private subscription: CoreSubscription | null = null;
  private statsTimer: ReturnType<typeof setInterval> | null = null;
  private reconnectTimer: ReturnType<typeof setTimeout> | null = null;
  private generation = 0;
  private started = false;
  private reconnecting = false;

  private desiredViewport: readonly string[] | null = null;
  private viewportDirty = false;
  private viewportInFlight = false;
  private viewportEpoch = 0;
  private lastViewportSentAt: number | null = null;
  private viewportTimer: ReturnType<typeof setTimeout> | null = null;

  constructor(options: TorrentsStoreOptions = {}) {
    this.api = {
      subscribeCore,
      setCoreViewport,
      listLabels,
      deleteLabel: deleteLabelCommand,
      listTorrents,
      getGlobalStats,
      removeTorrent,
      pauseTorrent,
      resumeTorrent,
      forceStartTorrent,
      forceRecheckTorrent,
      setQueueOrder,
      setTorrentLabels,
      ...options.api,
    };
    this.reportError = options.reportError ?? ((error) => errorToasts.pushAppError(error));
    this.viewportThrottleMs = options.viewportThrottleMs ?? VIEWPORT_THROTTLE_MS;
    this.reconnectDelayMs = options.reconnectDelayMs ?? RECONNECT_DELAY_MS;
  }

  /** Torrent rows in queue order. */
  get rows(): readonly TorrentDto_Serialize[] {
    return this.projection.rows;
  }

  /** Currently selected torrent row, if it is still present. */
  get selected(): TorrentDto_Serialize | undefined {
    const hash = this.selectedHash;
    if (hash === null) {
      return undefined;
    }
    return this.rows.find((row) => row.infoHash === hash);
  }

  /** Opens the core stream and loads labels and stats. */
  async start(): Promise<void> {
    if (this.started) {
      return;
    }
    this.started = true;
    this.generation += 1;
    const generation = this.generation;
    await this.connect(generation);
    await this.refreshSideData();
    if (this.statsTimer === null) {
      this.statsTimer = setInterval(() => {
        void this.refreshStats();
      }, STATS_REFRESH_MS);
    }
  }

  /** Closes the stream and stops polling. */
  stop(): void {
    this.started = false;
    this.generation += 1;
    this.subscription?.close();
    this.subscription = null;
    if (this.statsTimer !== null) {
      clearInterval(this.statsTimer);
      this.statsTimer = null;
    }
    if (this.reconnectTimer !== null) {
      clearTimeout(this.reconnectTimer);
      this.reconnectTimer = null;
    }
    if (this.viewportTimer !== null) {
      clearTimeout(this.viewportTimer);
      this.viewportTimer = null;
    }
    this.viewportEpoch += 1;
    this.viewportInFlight = false;
    this.viewportDirty = false;
    this.desiredViewport = null;
    this.lastViewportSentAt = null;
    this.reconnecting = false;
  }

  /**
   * Reports the rows the UI is rendering so the shell can limit statistics
   * deltas to visible entries. Reports are coalesced to the throttle window;
   * the latest desired viewport is resent after every fresh snapshot.
   */
  setViewport(hashes: readonly string[]): void {
    const normalized = normalizeViewport(hashes);
    if (sameViewport(this.desiredViewport, normalized)) {
      return;
    }
    this.desiredViewport = normalized;
    this.viewportDirty = true;
    if (!this.started || this.projection.status !== "current") {
      return;
    }
    this.scheduleViewportFlush();
  }

  private scheduleViewportFlush(immediate = false): void {
    if (!this.started || !this.viewportDirty || this.desiredViewport === null) {
      return;
    }
    if (this.viewportInFlight) {
      return;
    }
    if (this.viewportTimer !== null) {
      if (!immediate) {
        return;
      }
      clearTimeout(this.viewportTimer);
      this.viewportTimer = null;
    }
    const elapsed =
      this.lastViewportSentAt === null
        ? Number.POSITIVE_INFINITY
        : Date.now() - this.lastViewportSentAt;
    const wait = immediate ? 0 : Math.max(0, this.viewportThrottleMs - elapsed);
    if (wait <= 0) {
      this.flushViewport();
      return;
    }
    this.viewportTimer = setTimeout(() => {
      this.viewportTimer = null;
      if (this.started && this.projection.status === "current") {
        this.scheduleViewportFlush();
      }
    }, wait);
  }

  private flushViewport(): void {
    const hashes = this.desiredViewport;
    if (!this.started || hashes === null) {
      return;
    }
    const epoch = this.viewportEpoch;
    this.viewportInFlight = true;
    this.viewportDirty = false;
    this.lastViewportSentAt = Date.now();
    void this.api.setCoreViewport(hashes).then(
      () => {
        if (epoch !== this.viewportEpoch) {
          return;
        }
        this.viewportInFlight = false;
        if (this.started && this.viewportDirty) {
          this.scheduleViewportFlush();
        }
      },
      (error: unknown) => {
        if (epoch !== this.viewportEpoch) {
          return;
        }
        this.viewportInFlight = false;
        this.viewportDirty = true;
        this.reportError(toAppError(error));
        if (this.started) {
          this.scheduleViewportFlush();
        }
      },
    );
  }

  private handleStreamCurrent(): void {
    if (this.viewportTimer !== null) {
      clearTimeout(this.viewportTimer);
      this.viewportTimer = null;
    }
    this.viewportEpoch += 1;
    this.viewportInFlight = false;
    this.lastViewportSentAt = null;
    this.viewportDirty = this.desiredViewport !== null;
    if (this.desiredViewport !== null) {
      this.scheduleViewportFlush(true);
    }
  }

  private async connect(generation: number): Promise<void> {
    try {
      this.projection = resetTorrentStream(this.projection);
      const subscription = await this.api.subscribeCore((envelope) => {
        if (generation !== this.generation || !this.started) {
          return;
        }
        const previousStatus = this.projection.status;
        const result = applyTorrentEnvelope(this.projection, envelope);
        this.projection = result.state;
        if (result.accepted && previousStatus !== "current" && result.state.status === "current") {
          this.handleStreamCurrent();
        }
        if (!result.accepted) {
          this.scheduleReconnect(generation);
        }
      });
      if (generation !== this.generation || !this.started) {
        subscription.close();
        return;
      }
      this.subscription?.close();
      this.subscription = subscription;
      this.reconnecting = false;
      // The channel delivers the snapshot asynchronously; if it has not
      // arrived yet the projection stays idle and the next envelope applies.
    } catch (error) {
      this.reportError(toAppError(error));
    }
  }

  private scheduleReconnect(generation: number): void {
    if (this.reconnecting || !this.started || generation !== this.generation) {
      return;
    }
    this.reconnecting = true;
    this.subscription?.close();
    this.subscription = null;
    this.reconnectTimer = setTimeout(() => {
      this.reconnectTimer = null;
      this.reconnecting = false;
      if (this.started && generation === this.generation) {
        void this.connect(generation);
      }
    }, this.reconnectDelayMs);
  }

  /** Reloads labels and session stats; failures surface as error toasts. */
  async refreshSideData(): Promise<void> {
    await Promise.all([this.refreshLabels(), this.refreshStats()]);
  }

  async refreshLabels(): Promise<void> {
    try {
      this.labels = await this.api.listLabels();
    } catch (error) {
      this.reportError(toAppError(error));
    }
  }

  async refreshStats(): Promise<void> {
    try {
      this.stats = await this.api.getGlobalStats();
    } catch (error) {
      this.reportError(toAppError(error));
    }
  }

  /** Announces a status message through the polite live region. */
  announce(message: string): void {
    this.status = message;
  }

  select(infoHash: string | null): void {
    this.selectedHash = infoHash;
  }

  /** Folds a command response row into the local projection immediately. */
  upsertLocal(row: TorrentDto_Serialize): void {
    const rows: TorrentDto_Serialize[] = this.projection.rows.filter(
      (existing) => existing.infoHash !== row.infoHash,
    );
    rows.push(row);
    this.projection = {
      ...this.projection,
      rows: sortRows(rows),
    };
  }

  removeLocal(infoHash: string): void {
    this.projection = {
      ...this.projection,
      rows: this.projection.rows.filter((row) => row.infoHash !== infoHash),
    };
    if (this.selectedHash === infoHash) {
      this.selectedHash = null;
    }
  }

  async pause(infoHash: string): Promise<TorrentDto_Serialize> {
    const row = await this.api.pauseTorrent(infoHash);
    this.upsertLocal(row);
    await this.refreshStats();
    return row;
  }

  async resume(infoHash: string): Promise<TorrentDto_Serialize> {
    const row = await this.api.resumeTorrent(infoHash);
    this.upsertLocal(row);
    await this.refreshStats();
    return row;
  }

  async forceStart(infoHash: string): Promise<TorrentDto_Serialize> {
    const row = await this.api.forceStartTorrent(infoHash);
    this.upsertLocal(row);
    await this.refreshStats();
    return row;
  }

  async recheck(infoHash: string): Promise<TorrentDto_Serialize> {
    const row = await this.api.forceRecheckTorrent(infoHash);
    this.upsertLocal(row);
    return row;
  }

  async remove(infoHash: string, deleteFiles: boolean): Promise<void> {
    await this.api.removeTorrent(infoHash, deleteFiles);
    this.removeLocal(infoHash);
    await this.refreshStats();
  }

  async saveLabels(infoHash: string, labels: string[]): Promise<TorrentDto_Serialize> {
    const row = await this.api.setTorrentLabels(infoHash, labels);
    this.upsertLocal(row);
    await this.refreshLabels();
    return row;
  }

  async deleteLabel(name: string): Promise<boolean> {
    const deleted = await this.api.deleteLabel(name);
    if (deleted) {
      // Labels are removed from every row by the core; reload rows and labels.
      const rows = await this.api.listTorrents();
      this.projection = { ...this.projection, rows: sortRows([...rows]) };
    }
    await this.refreshLabels();
    return deleted;
  }

  /**
   * Moves a torrent one position up or down and persists the full order.
   * Returns true when the order changed.
   */
  async moveQueue(infoHash: string, delta: -1 | 1): Promise<boolean> {
    const order = this.rows.map((row) => row.infoHash);
    const index = order.indexOf(infoHash);
    const target = index + delta;
    if (index < 0 || target < 0 || target >= order.length) {
      return false;
    }
    const swapped = [...order];
    const current = swapped[index];
    const neighbour = swapped[target];
    if (current === undefined || neighbour === undefined) {
      return false;
    }
    swapped[index] = neighbour;
    swapped[target] = current;
    await this.api.setQueueOrder(swapped);
    // Optimistic local reorder; the stream delta confirms it.
    const positions: Record<string, number> = {};
    swapped.forEach((hash, position) => {
      positions[hash] = position;
    });
    this.projection = {
      ...this.projection,
      rows: sortRows(
        this.rows.map((row) => {
          const position = positions[row.infoHash];
          return position === undefined ? row : { ...row, queuePosition: position };
        }),
      ),
    };
    return true;
  }
}

export const torrents = new TorrentsStore();
