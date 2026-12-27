// The only module that talks to the Tauri shell.
//
// The types below are written by hand to mirror the serialized payloads of
// `apps/app/src-tauri/src/hello.rs`. Typed command generation replaces them in
// T0.7; until then this file is the single boundary between UI and native code.

import { invoke } from "@tauri-apps/api/core";

export type HelloPhase =
  "idle" | "starting" | "downloading" | "paused" | "seeding" | "stopped" | "error";

export type PermissionState = "granted" | "denied" | "prompt" | "prompt-with-rationale" | "unknown";

export type NetworkTransport =
  "none" | "wifi" | "cellular" | "ethernet" | "vpn" | "bluetooth" | "usb" | "other";

export interface HelloError {
  code: string;
  message: string;
}

export interface StorageInfo {
  platform: string;
  appSpecificExternalDir: string | null;
  internalFilesDir: string;
  internalCacheDir: string | null;
  externalStorageState: string;
  externalStorageEmulated: boolean | null;
  externalFilesDirs: string[];
  internalAvailableBytes: number | null;
  internalTotalBytes: number | null;
  externalAvailableBytes: number | null;
  externalTotalBytes: number | null;
}

export interface DeviceInfo {
  apiLevel: number;
  model: string;
  manufacturer: string;
  device: string;
  release: string;
}

export interface LaunchConfig {
  action: string;
  hasExtras: boolean;
  url: string;
  autoStart: boolean;
  rateLimitBps: number;
  wifiOnly: boolean;
}

export interface ServiceState {
  running: boolean;
  paused: boolean;
  startedAtMs: number;
  lastAction: string;
  actionSeq: number;
  startCount: number;
  stopCount: number;
  destroyedCount: number;
  timedOut: boolean;
  timeoutCount: number;
  lastStartError: string;
  title: string;
  text: string;
  updatedAtMs: number;
}

export interface NetworkStatus {
  connected: boolean;
  transport: NetworkTransport;
  validated: boolean;
  metered: boolean;
  vpnActive: boolean;
  availableTransports: NetworkTransport[];
}

export interface PermissionStates {
  postNotification: PermissionState;
  localNetwork: PermissionState;
}

export interface HelloStatus {
  phase: HelloPhase;
  torrentUrl: string | null;
  torrentName: string | null;
  infoHash: string | null;
  progressBytes: number;
  totalBytes: number;
  uploadedBytes: number;
  downloadBps: number;
  finished: boolean;
  torrentState: string;
  userPaused: boolean;
  wifiOnly: boolean;
  wifiPaused: boolean;
  active: boolean;
  rateLimitBps: number | null;
  service: ServiceState;
  network: NetworkStatus | null;
  device: DeviceInfo | null;
  permissions: PermissionStates | null;
  storage: StorageInfo | null;
  rootDir: string | null;
  downloadDir: string | null;
  sessionDir: string | null;
  restoredFromPersistence: boolean;
  lastError: string | null;
  recentEvents: string[];
  uptimeMs: number;
}

/** Turns a rejected command into text for the status banner. */
export function formatError(error: unknown): string {
  if (typeof error === "string") return error;
  if (error !== null && typeof error === "object") {
    const candidate = error as { code?: unknown; message?: unknown };
    if (typeof candidate.code === "string" && typeof candidate.message === "string") {
      return `${candidate.code}: ${candidate.message}`;
    }
    if (typeof candidate.message === "string") return candidate.message;
  }
  return "Unexpected error";
}

export function getStatus(): Promise<HelloStatus> {
  return invoke<HelloStatus>("hello_get_status");
}

export function getLaunchConfig(): Promise<LaunchConfig> {
  return invoke<LaunchConfig>("hello_get_launch_config");
}

export function startTorrent(
  url: string | null,
  rateLimitBps: number | null,
): Promise<HelloStatus> {
  return invoke<HelloStatus>("hello_start", { url, rateLimitBps });
}

export function pauseTorrent(): Promise<HelloStatus> {
  return invoke<HelloStatus>("hello_pause");
}

export function resumeTorrent(): Promise<HelloStatus> {
  return invoke<HelloStatus>("hello_resume");
}

export function stopTorrent(): Promise<HelloStatus> {
  return invoke<HelloStatus>("hello_stop");
}

export function refreshStatus(): Promise<HelloStatus> {
  return invoke<HelloStatus>("hello_refresh");
}

export function setWifiOnly(enabled: boolean): Promise<HelloStatus> {
  return invoke<HelloStatus>("hello_set_wifi_only", { enabled });
}

export function requestNotifications(): Promise<PermissionStates> {
  return invoke<PermissionStates>("hello_request_notifications");
}

export function requestLocalNetwork(): Promise<PermissionStates> {
  return invoke<PermissionStates>("hello_request_local_network");
}
