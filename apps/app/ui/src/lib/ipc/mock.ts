// Dev-only mock of the Tauri IPC boundary (T2.3).
//
// Loaded through a dynamic import guarded by `initIpc()` in `index.ts`, so it
// only runs in Vite dev/test or `vite build --mode mock`. Production builds
// must never contain this module; `scripts/check-production-bundle.mjs` fails
// the build if its markers leak. Command semantics mirror the Rust
// `sample_roundtrip` contract (crates/swarm-ipc/src/sample.rs).

import type { Channel } from "@tauri-apps/api/core";
import { mockIPC } from "@tauri-apps/api/mocks";

import {
  IPC_PROTOCOL_VERSION,
  type AppError,
  type EventEnvelope,
  type SampleRequest,
  type SampleResponse,
  type SampleStreamEvent,
} from "./bindings";

const MOCK_IPC_MARKER = "swarm-mock-ipc";
const SAMPLE_MAX_LABEL_CHARS = 64;
const SAMPLE_MAX_INCREMENT = 1000;
const SAMPLE_SNAPSHOT_SEQ = 1;
const SAMPLE_DELTA_SEQ = 2;

interface MockInternals {
  runCallback?: (id: number, data: unknown) => void;
}

/** Matches Rust `char::is_control` (Unicode general category Cc). */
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

function validateRequest(request: SampleRequest): AppError | null {
  // Rust counts Unicode scalar values, not UTF-16 code units.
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

function isChannelLike(value: unknown): value is Channel<EventEnvelope<SampleStreamEvent>> {
  return (
    typeof value === "object" &&
    value !== null &&
    "id" in value &&
    typeof (value as { id?: unknown }).id === "number"
  );
}

function deliver(
  channel: Channel<EventEnvelope<SampleStreamEvent>>,
  index: number,
  message: EventEnvelope<SampleStreamEvent>,
): void {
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
  if (!isChannelLike(onEvent)) {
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

/** Installs the browser mock for every command the UI may invoke. */
export function installMockIpc(): void {
  mockIPC((cmd, payload) => {
    if (cmd === "ipc_sample_roundtrip") {
      return handleSampleRoundtrip(payload);
    }
    throw new Error(`${MOCK_IPC_MARKER}: unsupported command ${cmd}`);
  });
}
