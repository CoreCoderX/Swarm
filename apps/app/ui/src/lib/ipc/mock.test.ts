import { clearMocks } from "@tauri-apps/api/mocks";
import { afterEach, beforeEach, describe, expect, test } from "vitest";

import { invoke } from "@tauri-apps/api/core";

import { formatError, runSampleRoundtrip, toAppError } from "./index";
import { installMockIpc } from "./mock";

const VALID_LABEL_LIMIT = 64;

async function rejection(request: { label: string; increment: number }): Promise<unknown> {
  try {
    await runSampleRoundtrip(request);
  } catch (error) {
    return error;
  }
  throw new Error("expected the mock command to reject");
}

beforeEach(() => {
  installMockIpc();
});

afterEach(() => {
  clearMocks();
});

describe("dev mock IPC", () => {
  test("mirrors the sample round-trip stream and response", async () => {
    const run = await runSampleRoundtrip({ label: "swarm", increment: 7 });

    expect(run.attempts).toBe(1);
    expect(run.events).toBe(2);
    expect(run.rejection).toBeNull();
    expect(run.projection).toEqual({
      status: "current",
      label: "swarm",
      counter: 7,
      lastSeq: 2,
    });
    expect(run.response).toEqual({
      label: "swarm",
      counter: 7,
      snapshotSeq: 1,
      deltaSeq: 2,
    });
  });

  test.each([
    [
      { label: "", increment: 7 },
      { field: "label", rule: "empty" },
    ],
    [
      { label: "   ", increment: 7 },
      { field: "label", rule: "empty" },
    ],
    [
      { label: "a".repeat(VALID_LABEL_LIMIT + 1), increment: 7 },
      { field: "label", rule: "too_long", limit: "64" },
    ],
    [
      { label: "line\nbreak", increment: 7 },
      { field: "label", rule: "control_character" },
    ],
    [
      { label: "swarm", increment: 0 },
      { field: "increment", rule: "out_of_range", min: "1", max: "1000" },
    ],
    [
      { label: "swarm", increment: 1001 },
      { field: "increment", rule: "out_of_range", min: "1", max: "1000" },
    ],
    [
      { label: "swarm", increment: 1.5 },
      { field: "increment", rule: "out_of_range", min: "1", max: "1000" },
    ],
  ])("rejects %o with the Rust error envelope", async (request, details) => {
    const error = await rejection(request);

    expect(error).toEqual({
      code: "invalid_request",
      message_key: "error.ipc.invalid_request",
      details,
    });
    expect(formatError(error)).toBe("The request was not valid.");
  });

  test("counts label length in Unicode scalar values", async () => {
    const label = "\u{1f600}".repeat(VALID_LABEL_LIMIT);
    expect(label.length).toBeGreaterThan(VALID_LABEL_LIMIT);

    const run = await runSampleRoundtrip({ label, increment: 1 });

    expect(run.projection.label).toBe(label);
    expect(run.projection.counter).toBe(1);
  });

  test("accepts the boundary increment and label length", async () => {
    const label = "x".repeat(VALID_LABEL_LIMIT);
    const run = await runSampleRoundtrip({ label, increment: 1000 });

    expect(run.projection).toEqual({
      status: "current",
      label,
      counter: 1000,
      lastSeq: 2,
    });
  });

  test("normalizes unknown commands to an unavailable transport error", async () => {
    const caught = await invoke("not_a_real_command").catch((error: unknown) => error);

    expect(caught).toBeInstanceOf(Error);
    expect(toAppError(caught)).toEqual({
      code: "ipc_unavailable",
      message_key: "error.ipc.unavailable",
      details: {},
    });
  });
});
