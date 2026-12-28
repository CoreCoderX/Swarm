import { Channel } from "@tauri-apps/api/core";
import { clearMocks, mockIPC } from "@tauri-apps/api/mocks";
import { afterEach, describe, expect, test } from "vitest";

import type { EventEnvelope, SampleRequest, SampleResponse, SampleStreamEvent } from "./bindings";
import { IPC_PROTOCOL_VERSION, formatError, runSampleRoundtrip, toAppError } from "./index";

interface MockInternals {
  runCallback: (id: number, data: unknown) => void;
}

interface RecordedCall {
  cmd: string;
  request: unknown;
  channel: number;
  isChannel: boolean;
}

function internals(): MockInternals {
  const scope = window as unknown as { __TAURI_INTERNALS__?: MockInternals };
  const value = scope.__TAURI_INTERNALS__;
  if (value === undefined || typeof value.runCallback !== "function") {
    throw new Error("Tauri mock IPC is not installed");
  }
  return value;
}

function recordCall(cmd: string, payload: unknown): RecordedCall {
  if (typeof payload !== "object" || payload === null) {
    throw new Error("invoke payload is not an object");
  }
  const { onEvent, request } = payload as Record<string, unknown>;
  if (typeof onEvent !== "object" || onEvent === null || !("id" in onEvent)) {
    throw new Error("onEvent is not a Channel");
  }
  const id = onEvent.id;
  if (typeof id !== "number") {
    throw new Error("onEvent channel id is missing");
  }
  return { cmd, request, channel: id, isChannel: onEvent instanceof Channel };
}

function deliver(channel: number, index: number, message: unknown): void {
  internals().runCallback(channel, { index, message });
}

function snapshotEnvelope(
  seq: number,
  label: string,
  counter: number,
  protocolVersion = IPC_PROTOCOL_VERSION,
): EventEnvelope<SampleStreamEvent> {
  return {
    protocolVersion,
    seq,
    emittedAtMs: 1_798_425_600_000,
    payload: { type: "snapshot", snapshot: { label, counter } },
  };
}

function deltaEnvelope(seq: number, counterDelta: number): EventEnvelope<SampleStreamEvent> {
  return {
    protocolVersion: IPC_PROTOCOL_VERSION,
    seq,
    emittedAtMs: 1_798_425_600_000,
    payload: { type: "delta", delta: { counterDelta } },
  };
}

function sampleResponse(increment: number): SampleResponse {
  return { label: "swarm", counter: increment, snapshotSeq: 1, deltaSeq: 2 };
}

afterEach(() => {
  clearMocks();
});

describe("generated sample command round-trip", () => {
  test("streams snapshot then delta through a typed channel", async () => {
    const calls: RecordedCall[] = [];
    mockIPC((cmd, payload) => {
      if (cmd !== "ipc_sample_roundtrip") {
        throw new Error(`unexpected command ${cmd}`);
      }
      const call = recordCall(cmd, payload);
      calls.push(call);
      deliver(call.channel, 0, snapshotEnvelope(1, "swarm", 0));
      deliver(call.channel, 1, deltaEnvelope(2, 7));
      return sampleResponse(7);
    });

    const request: SampleRequest = { label: "swarm", increment: 7 };
    const run = await runSampleRoundtrip(request);

    expect(calls).toHaveLength(1);
    const call = calls[0];
    expect(call?.cmd).toBe("ipc_sample_roundtrip");
    expect(call?.request).toEqual(request);
    expect(call?.isChannel).toBe(true);
    expect(run.attempts).toBe(1);
    expect(run.events).toBe(2);
    expect(run.rejection).toBeNull();
    expect(run.projection).toEqual({ status: "current", label: "swarm", counter: 7, lastSeq: 2 });
    expect(run.response).toEqual({ label: "swarm", counter: 7, snapshotSeq: 1, deltaSeq: 2 });
  });

  test("normalizes a typed error envelope and localizes its message key", async () => {
    const envelope = {
      code: "invalid_request",
      message_key: "error.ipc.invalid_request",
      details: { field: "increment", rule: "out_of_range" },
    };
    mockIPC((cmd) => {
      if (cmd === "ipc_sample_roundtrip") {
        throw envelope;
      }
      throw new Error(`unexpected command ${cmd}`);
    });

    await expect(runSampleRoundtrip({ label: "swarm", increment: 0 })).rejects.toEqual(envelope);
    expect(formatError(envelope)).toBe("The request was not valid.");
  });

  test("requests a fresh snapshot when the first stream has a gap", async () => {
    let attempts = 0;
    mockIPC((cmd, payload) => {
      if (cmd !== "ipc_sample_roundtrip") {
        throw new Error(`unexpected command ${cmd}`);
      }
      attempts += 1;
      const call = recordCall(cmd, payload);
      if (attempts === 1) {
        deliver(call.channel, 0, snapshotEnvelope(1, "swarm", 0));
        deliver(call.channel, 1, deltaEnvelope(3, 7));
      } else {
        deliver(call.channel, 0, snapshotEnvelope(1, "swarm", 0));
        deliver(call.channel, 1, deltaEnvelope(2, 7));
      }
      return sampleResponse(7);
    });

    const run = await runSampleRoundtrip({ label: "swarm", increment: 7 });

    expect(attempts).toBe(2);
    expect(run.attempts).toBe(2);
    expect(run.events).toBe(2);
    expect(run.rejection).toBeNull();
    expect(run.projection).toEqual({ status: "current", label: "swarm", counter: 7, lastSeq: 2 });
  });

  test("surfaces staleness when the resubscribe also fails", async () => {
    mockIPC((cmd, payload) => {
      if (cmd !== "ipc_sample_roundtrip") {
        throw new Error(`unexpected command ${cmd}`);
      }
      const call = recordCall(cmd, payload);
      deliver(call.channel, 0, snapshotEnvelope(1, "swarm", 0));
      deliver(call.channel, 1, deltaEnvelope(5, 7));
      return sampleResponse(7);
    });

    const run = await runSampleRoundtrip({ label: "swarm", increment: 7 });

    expect(run.attempts).toBe(2);
    expect(run.rejection).toBe("sequence_gap");
    expect(run.projection).toEqual({ status: "stale", label: "swarm", counter: 0, lastSeq: 1 });
  });
});

describe("error envelope normalization", () => {
  test("turns framework rejections into ipc_unavailable", async () => {
    mockIPC(() => {
      throw new Error("window.__TAURI_INTERNALS__ is undefined");
    });

    await expect(runSampleRoundtrip({ label: "swarm", increment: 7 })).rejects.toEqual({
      code: "ipc_unavailable",
      message_key: "error.ipc.unavailable",
      details: {},
    });
    expect(formatError(new Error("boom"))).toBe(
      "The app shell is not reachable. Restart Swarm and try again.",
    );
  });

  test("falls back to the internal message for unknown keys", () => {
    const unknown = { code: "future_code", message_key: "error.future.unknown", details: {} };
    expect(formatError(unknown)).toBe("Something went wrong inside the app.");
  });

  test("rejects envelopes with non-string details", () => {
    const malformed = {
      code: "invalid_request",
      message_key: "error.ipc.invalid_request",
      details: 7,
    };
    expect(toAppError(malformed)).toEqual({
      code: "ipc_unavailable",
      message_key: "error.ipc.unavailable",
      details: {},
    });
  });

  test("copies a valid envelope without extra fields", () => {
    const envelope = {
      code: "invalid_request",
      message_key: "error.ipc.invalid_request",
      details: { field: "increment", rule: "out_of_range" },
      extra: true,
    };
    expect(toAppError(envelope)).toEqual({
      code: "invalid_request",
      message_key: "error.ipc.invalid_request",
      details: { field: "increment", rule: "out_of_range" },
    });
  });
});
