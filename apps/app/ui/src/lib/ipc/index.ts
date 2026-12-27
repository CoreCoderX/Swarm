// The only module that talks to the Tauri shell (AGENT.md §4).
//
// Command names, argument names, and DTOs come from the generated
// `bindings.ts` (ADR-0007). This module adds error normalization and the
// snapshot + delta stream rules; it adds no hand-written wire types.

import { Channel } from "@tauri-apps/api/core";

import {
  commands,
  type EventEnvelope,
  type HelloStatus_Serialize,
  type LaunchConfig_Serialize,
  type NetworkStatus_Serialize,
  type PermissionStates_Serialize,
  type SampleRequest,
  type SampleResponse,
  type SampleStreamEvent,
  type ServiceState_Serialize,
  type StorageInfo_Serialize,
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
  DeviceInfo,
  EventEnvelope,
  HelloPhase,
  NetworkTransport,
  PermissionState,
  SampleRequest,
  SampleResponse,
  SampleStreamEvent,
} from "./bindings";
export { formatError, toAppError } from "./errors";
export { EMPTY_SAMPLE_PROJECTION, applySampleEnvelope } from "./projection";
export type { SampleProjection, StreamRejection } from "./projection";

/** Status snapshot returned by the hello commands. */
export type HelloStatus = HelloStatus_Serialize;
/** Launch parameters returned by `hello_get_launch_config`. */
export type LaunchConfig = LaunchConfig_Serialize;
/** Runtime permission snapshots returned by the hello commands. */
export type PermissionStates = PermissionStates_Serialize;
/** Network facts reported on Android. */
export type NetworkStatus = NetworkStatus_Serialize;
/** Foreground service state reported on Android. */
export type ServiceState = ServiceState_Serialize;
/** Storage facts reported by the platform plugin. */
export type StorageInfo = StorageInfo_Serialize;

async function normalized<T>(call: () => Promise<T>): Promise<T> {
  try {
    return await call();
  } catch (error) {
    throw toAppError(error);
  }
}

export function getStatus(): Promise<HelloStatus> {
  return normalized(() => commands.helloGetStatus());
}

export function getLaunchConfig(): Promise<LaunchConfig> {
  return normalized(() => commands.helloGetLaunchConfig());
}

export function startTorrent(
  url: string | null,
  rateLimitBps: number | null,
): Promise<HelloStatus> {
  return normalized(() => commands.helloStart(url, rateLimitBps));
}

export function pauseTorrent(): Promise<HelloStatus> {
  return normalized(() => commands.helloPause());
}

export function resumeTorrent(): Promise<HelloStatus> {
  return normalized(() => commands.helloResume());
}

export function stopTorrent(): Promise<HelloStatus> {
  return normalized(() => commands.helloStop());
}

export function refreshStatus(): Promise<HelloStatus> {
  return normalized(() => commands.helloRefresh());
}

export function setWifiOnly(enabled: boolean): Promise<HelloStatus> {
  return normalized(() => commands.helloSetWifiOnly(enabled));
}

export function requestNotifications(): Promise<PermissionStates> {
  return normalized(() => commands.helloRequestNotifications());
}

export function requestLocalNetwork(): Promise<PermissionStates> {
  return normalized(() => commands.helloRequestLocalNetwork());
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
