// Event projection store for the sample IPC round-trip (T2.3).
//
// Rust owns the stream; this store only dispatches the command through the IPC
// module and keeps the read-only projection rebuilt from snapshots + deltas.
// Command failures become typed error state and are reported to the error
// toast store keyed by error code.

import {
  EMPTY_SAMPLE_PROJECTION,
  formatError,
  runSampleRoundtrip,
  toAppError,
  type AppError,
  type SampleProjection,
  type SampleRequest,
  type SampleRun,
} from "#lib/ipc/index.ts";
import { errorToasts } from "./errors.svelte.ts";

export type SampleRunner = (request: SampleRequest) => Promise<SampleRun>;
export type ErrorReporter = (error: AppError) => void;
export type ErrorDismisser = (code: string) => void;

export interface SampleStoreOptions {
  runner?: SampleRunner;
  reportError?: ErrorReporter;
  dismissError?: ErrorDismisser;
}

export class SampleStore {
  projection = $state<SampleProjection>(EMPTY_SAMPLE_PROJECTION);
  lastRun = $state<SampleRun | null>(null);
  error = $state<AppError | null>(null);
  running = $state(false);

  private readonly runner: SampleRunner;
  private readonly report: ErrorReporter;
  private readonly dismiss: ErrorDismisser;

  constructor(options: SampleStoreOptions = {}) {
    this.runner = options.runner ?? runSampleRoundtrip;
    this.report =
      options.reportError ??
      ((error) => {
        errorToasts.pushAppError(error);
      });
    this.dismiss =
      options.dismissError ??
      ((code) => {
        errorToasts.dismiss(code);
      });
  }

  /** Localized message for the last command error, if any. */
  get errorMessage(): string | null {
    return this.error === null ? null : formatError(this.error);
  }

  /**
   * Runs one sample round-trip. Returns `null` when a run is already in flight
   * or the command failed; failures are kept in `error` and reported.
   */
  async run(request: SampleRequest): Promise<SampleRun | null> {
    if (this.running) {
      return null;
    }
    this.running = true;
    try {
      const run = await this.runner(request);
      const previousError = this.error;
      this.lastRun = run;
      this.projection = run.projection;
      this.error = null;
      if (previousError !== null) {
        this.dismiss(previousError.code);
      }
      return run;
    } catch (caught) {
      const error = toAppError(caught);
      this.error = error;
      this.lastRun = null;
      this.projection = { ...this.projection, status: "stale" };
      this.report(error);
      return null;
    } finally {
      this.running = false;
    }
  }
}

export const sampleStore = new SampleStore();
