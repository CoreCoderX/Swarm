// The only module that talks to the Tauri shell (AGENT.md §4).
//
// Command names, argument names, and DTOs come from the generated
// `bindings.ts` (ADR-0007). This module adds error normalization and the
// snapshot + delta stream rules; it adds no hand-written wire types.

import { Channel, isTauri } from "@tauri-apps/api/core";

import {
  commands,
  type EventEnvelope,
  type SampleRequest,
  type SampleResponse,
  type SampleStreamEvent,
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
  AppError,
  EventEnvelope,
  SampleRequest,
  SampleResponse,
  SampleStreamEvent,
} from "./bindings";
export { errorMessageKey, formatError, toAppError } from "./errors";
export { EMPTY_SAMPLE_PROJECTION, applySampleEnvelope } from "./projection";
export type { SampleProjection, StreamRejection } from "./projection";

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
