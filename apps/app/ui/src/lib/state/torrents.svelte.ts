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
  subscribeCore,
  toAppError,
  type CoreSubscription,
  type GlobalStatsDto,
  type LabelDto,
  type TorrentDto_Serialize,
  type TorrentProjection,
} from "#lib/ipc/index.ts";
import { errorToasts } from "./errors.svelte.ts";

const STATS_REFRESH_MS = 2000;
const RECONNECT_DELAY_MS = 1000;

function sortRows(rows: TorrentDto_Serialize[]): TorrentDto_Serialize[] {
  return rows.sort((left, right) => left.queuePosition - right.queuePosition);
}

export class TorrentsStore {
  projection = $state<TorrentProjection>(EMPTY_TORRENT_PROJECTION);
  stats = $state<GlobalStatsDto | null>(null);
  labels = $state<LabelDto[]>([]);
  selectedHash = $state<string | null>(null);
  /** Polite status text announced after completed actions. */
  status = $state("");

  private subscription: CoreSubscription | null = null;
  private statsTimer: ReturnType<typeof setInterval> | null = null;
  private reconnectTimer: ReturnType<typeof setTimeout> | null = null;
  private generation = 0;
  private started = false;
  private reconnecting = false;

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
    this.reconnecting = false;
  }

  private async connect(generation: number): Promise<void> {
    try {
      this.projection = resetTorrentStream(this.projection);
      const subscription = await subscribeCore((envelope) => {
        if (generation !== this.generation || !this.started) {
          return;
        }
        const result = applyTorrentEnvelope(this.projection, envelope);
        this.projection = result.state;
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
      errorToasts.push(toAppError(error));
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
    }, RECONNECT_DELAY_MS);
  }

  /** Reloads labels and session stats; failures surface as error toasts. */
  async refreshSideData(): Promise<void> {
    await Promise.all([this.refreshLabels(), this.refreshStats()]);
  }

  async refreshLabels(): Promise<void> {
    try {
      this.labels = await listLabels();
    } catch (error) {
      errorToasts.push(toAppError(error));
    }
  }

  async refreshStats(): Promise<void> {
    try {
      this.stats = await getGlobalStats();
    } catch (error) {
      errorToasts.push(toAppError(error));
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
    const row = await pauseTorrent(infoHash);
    this.upsertLocal(row);
    await this.refreshStats();
    return row;
  }

  async resume(infoHash: string): Promise<TorrentDto_Serialize> {
    const row = await resumeTorrent(infoHash);
    this.upsertLocal(row);
    await this.refreshStats();
    return row;
  }

  async forceStart(infoHash: string): Promise<TorrentDto_Serialize> {
    const row = await forceStartTorrent(infoHash);
    this.upsertLocal(row);
    await this.refreshStats();
    return row;
  }

  async recheck(infoHash: string): Promise<TorrentDto_Serialize> {
    const row = await forceRecheckTorrent(infoHash);
    this.upsertLocal(row);
    return row;
  }

  async remove(infoHash: string, deleteFiles: boolean): Promise<void> {
    await removeTorrent(infoHash, deleteFiles);
    this.removeLocal(infoHash);
    await this.refreshStats();
  }

  async saveLabels(infoHash: string, labels: string[]): Promise<TorrentDto_Serialize> {
    const row = await setTorrentLabels(infoHash, labels);
    this.upsertLocal(row);
    await this.refreshLabels();
    return row;
  }

  async deleteLabel(name: string): Promise<boolean> {
    const deleted = await deleteLabelCommand(name);
    if (deleted) {
      // Labels are removed from every row by the core; reload rows and labels.
      const rows = await listTorrents();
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
    await setQueueOrder(swapped);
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
