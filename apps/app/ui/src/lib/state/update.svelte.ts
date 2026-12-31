// Update store: owns the update status stream subscription and forwards
// update intents (check, download and install, cancel) to the shell.
//
// Rust owns the updater state machine, release metadata sanitization, and
// fail-closed configuration. This store projects the snapshot + status stream
// and reconnects on protocol violations. Command responses are folded into the
// displayed status immediately so the screen never waits on a coalesced event.

import {
  cancelUpdate,
  checkForUpdate,
  downloadAndInstallUpdate,
  subscribeUpdate,
  toAppError,
  type AppError,
  type UpdateProjection,
  type UpdateStatusDto_Serialize,
  type UpdateSubscription,
} from "#lib/ipc/index.ts";
import {
  EMPTY_UPDATE_PROJECTION,
  applyUpdateEnvelope,
  resetUpdateStream,
} from "#lib/ipc/updateProjection.ts";
import { errorToasts } from "./errors.svelte.ts";

/** Injectable IPC surface for {@link UpdateStore}. */
export interface UpdateApi {
  subscribeUpdate: (onEnvelope: (envelope: unknown) => void) => Promise<UpdateSubscription>;
  checkForUpdate: () => Promise<UpdateStatusDto_Serialize>;
  downloadAndInstallUpdate: () => Promise<UpdateStatusDto_Serialize>;
  cancelUpdate: () => Promise<UpdateStatusDto_Serialize>;
}

/** Construction options for {@link UpdateStore}. */
export interface UpdateStoreOptions {
  /** Partial command overrides merged over the real IPC wrappers. */
  readonly api?: Partial<UpdateApi>;
  /** Receives normalized subscription failures; defaults to error toasts. */
  readonly reportError?: (error: AppError) => void;
  /** Delay before re-subscribing after a failed subscription or rejected envelope. */
  readonly reconnectDelayMs?: number;
}

/** Outcome of one update intent; failures stay inline in the update section. */
export type UpdateActionOutcome =
  | { readonly ok: true; readonly status: UpdateStatusDto_Serialize }
  | { readonly ok: false; readonly error: AppError };

const DEFAULT_RECONNECT_DELAY_MS = 1000;

/** Projection and command surface of the update stream. */
export class UpdateStore {
  /** Current projection of the update stream. */
  projection = $state<UpdateProjection>(EMPTY_UPDATE_PROJECTION);

  readonly #api: UpdateApi;
  readonly #reportError: (error: AppError) => void;
  readonly #reconnectDelayMs: number;

  #subscription: UpdateSubscription | null = null;
  #reconnectTimer: ReturnType<typeof setTimeout> | null = null;
  #generation = 0;
  #connection = 0;
  #started = false;
  #reconnecting = false;

  constructor(options: UpdateStoreOptions = {}) {
    this.#api = {
      subscribeUpdate,
      checkForUpdate,
      downloadAndInstallUpdate,
      cancelUpdate,
      ...options.api,
    };
    this.#reportError = options.reportError ?? ((error) => errorToasts.pushAppError(error));
    this.#reconnectDelayMs = options.reconnectDelayMs ?? DEFAULT_RECONNECT_DELAY_MS;
  }

  /** Connection state of the update stream. */
  get status(): UpdateProjection["status"] {
    return this.projection.status;
  }

  /** Last accepted update status, or `null` before the first snapshot. */
  get update(): UpdateStatusDto_Serialize | null {
    return this.projection.update;
  }

  /** Subscribes to the update stream. */
  async start(): Promise<void> {
    if (this.#started) {
      return;
    }
    this.#started = true;
    this.#generation += 1;
    await this.connect(this.#generation);
  }

  /** Closes the stream and keeps the last accepted status for reconnects. */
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
    this.projection = resetUpdateStream(this.projection);
  }

  /** Starts a release check on the selected channel. */
  check(): Promise<UpdateActionOutcome> {
    return this.run(() => this.#api.checkForUpdate());
  }

  /** Downloads, verifies, and starts installing the announced update. */
  downloadAndInstall(): Promise<UpdateActionOutcome> {
    return this.run(() => this.#api.downloadAndInstallUpdate());
  }

  /** Cancels an active update check or download. */
  cancel(): Promise<UpdateActionOutcome> {
    return this.run(() => this.#api.cancelUpdate());
  }

  private async run(call: () => Promise<UpdateStatusDto_Serialize>): Promise<UpdateActionOutcome> {
    try {
      const status = await call();
      this.projection = { ...this.projection, update: status };
      return { ok: true, status };
    } catch (caught) {
      return { ok: false, error: toAppError(caught) };
    }
  }

  private async connect(generation: number): Promise<void> {
    const connection = ++this.#connection;
    this.projection = resetUpdateStream(this.projection);
    try {
      const subscription = await this.#api.subscribeUpdate((envelope) => {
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
    const result = applyUpdateEnvelope(this.projection, envelope);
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

/** Shared update store used by the settings screen. */
export const updateStore = new UpdateStore();
