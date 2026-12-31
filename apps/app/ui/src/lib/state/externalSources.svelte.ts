// External-source store: owns the external-source stream subscription and the
// queue of `magnet:` links and `.torrent` files opened through the OS.
//
// Rust validates and queues sources; this store projects the snapshot + live
// sources, reconnects on protocol violations, and hands the oldest queued
// source to the torrent screen. The queue is preserved across reconnects so a
// source never disappears because the channel was replaced.

import {
  subscribeExternalSources,
  toAppError,
  type AppError,
  type AppPlatformDto,
  type ExternalSourceDto_Serialize,
  type ExternalSourceProjection,
  type ExternalSourceSubscription,
} from "#lib/ipc/index.ts";
import {
  EMPTY_EXTERNAL_SOURCE_PROJECTION,
  applyExternalSourceEnvelope,
  resetExternalSourceStream,
} from "#lib/ipc/externalSourceProjection.ts";
import { errorToasts } from "./errors.svelte.ts";

/** Injectable IPC surface for {@link ExternalSourcesStore}. */
export interface ExternalSourcesApi {
  subscribeExternalSources: (
    onEnvelope: (envelope: unknown) => void,
  ) => Promise<ExternalSourceSubscription>;
}

/** Construction options for {@link ExternalSourcesStore}. */
export interface ExternalSourcesStoreOptions {
  /** Partial command overrides merged over the real IPC wrappers. */
  readonly api?: Partial<ExternalSourcesApi>;
  /** Shorthand override for {@link ExternalSourcesApi.subscribeExternalSources}. */
  readonly subscribe?: ExternalSourcesApi["subscribeExternalSources"];
  /** Receives normalized command failures; defaults to error toasts. */
  readonly reportError?: (error: AppError) => void;
  /** Delay before re-subscribing after a rejected envelope. */
  readonly reconnectDelayMs?: number;
}

const DEFAULT_RECONNECT_DELAY_MS = 1000;

/** Projection and queue of external sources opened through the OS. */
export class ExternalSourcesStore {
  /** Current projection of the external-source stream. */
  projection = $state<ExternalSourceProjection>(EMPTY_EXTERNAL_SOURCE_PROJECTION);

  readonly #api: ExternalSourcesApi;
  readonly #reportError: (error: AppError) => void;
  readonly #reconnectDelayMs: number;

  #subscription: ExternalSourceSubscription | null = null;
  #reconnectTimer: ReturnType<typeof setTimeout> | null = null;
  #generation = 0;
  #connection = 0;
  #started = false;
  #reconnecting = false;

  constructor(options: ExternalSourcesStoreOptions = {}) {
    this.#api = {
      subscribeExternalSources,
      ...options.api,
      ...(options.subscribe === undefined ? {} : { subscribeExternalSources: options.subscribe }),
    };
    this.#reportError = options.reportError ?? ((error) => errorToasts.pushAppError(error));
    this.#reconnectDelayMs = options.reconnectDelayMs ?? DEFAULT_RECONNECT_DELAY_MS;
  }

  /** Queued sources, oldest first. */
  get queue(): readonly ExternalSourceDto_Serialize[] {
    return this.projection.queue;
  }

  /** Oldest queued source, if any. */
  get next(): ExternalSourceDto_Serialize | undefined {
    return this.projection.queue[0];
  }

  /** Subscribes to the external-source stream. */
  async start(): Promise<void> {
    if (this.#started) {
      return;
    }
    this.#started = true;
    this.#generation += 1;
    await this.connect(this.#generation);
  }

  /** Closes the stream and keeps unconsumed queued sources. */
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
    this.projection = resetExternalSourceStream(this.projection);
  }

  /** Removes the oldest queued source after the UI consumed it. */
  shift(): void {
    const first = this.projection.queue[0];
    if (first === undefined) {
      return;
    }
    this.projection = {
      ...this.projection,
      queue: this.projection.queue.slice(1),
    };
  }

  private async connect(generation: number): Promise<void> {
    const connection = ++this.#connection;
    this.projection = resetExternalSourceStream(this.projection);
    try {
      const subscription = await this.#api.subscribeExternalSources((envelope) => {
        this.handleEnvelope(generation, connection, envelope);
      });
      if (generation !== this.#generation || !this.#started || connection !== this.#connection) {
        subscription.close();
        return;
      }
      this.#subscription?.close();
      this.#subscription = subscription;
      this.#reconnecting = false;
    } catch (error) {
      if (generation === this.#generation && this.#started && connection === this.#connection) {
        this.#reportError(toAppError(error));
        this.scheduleReconnect(generation);
      }
    }
  }

  private handleEnvelope(generation: number, connection: number, envelope: unknown): void {
    if (generation !== this.#generation || connection !== this.#connection || !this.#started) {
      return;
    }
    const result = applyExternalSourceEnvelope(this.projection, envelope);
    this.projection = result.state;
    if (!result.accepted) {
      this.scheduleReconnect(generation);
    }
  }

  private scheduleReconnect(generation: number): void {
    if (this.#reconnecting || !this.#started || generation !== this.#generation) {
      return;
    }
    this.#reconnecting = true;
    // Invalidate callbacks captured by the failed connection.
    this.#connection += 1;
    this.#subscription?.close();
    this.#subscription = null;
    this.#reconnectTimer = setTimeout(() => {
      this.#reconnectTimer = null;
      this.#reconnecting = false;
      if (this.#started && generation === this.#generation) {
        void this.connect(generation);
      }
    }, this.#reconnectDelayMs);
  }
}

/** Shared external-source store used by the app shell and torrent screen. */
export const externalSources = new ExternalSourcesStore();

/**
 * Whether the platform shell delivers OS external sources to the app.
 *
 * Desktop shells forward file associations and deep links; Android delivers
 * `magnet:` links, shared magnet text, and shared `.torrent` files through the
 * mobile controller into the same external-source stream.
 */
export function supportsExternalSources(platform: AppPlatformDto): boolean {
  return platform === "desktop" || platform === "flatpak" || platform === "android";
}
