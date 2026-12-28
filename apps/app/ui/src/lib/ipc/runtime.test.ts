import { clearMocks } from "@tauri-apps/api/mocks";
import { afterEach, describe, expect, test, vi } from "vitest";

interface TauriScope {
  isTauri?: boolean;
  __TAURI_INTERNALS__?: unknown;
}

afterEach(() => {
  delete (globalThis as TauriScope).isTauri;
  clearMocks();
  delete (globalThis as TauriScope).__TAURI_INTERNALS__;
  vi.resetModules();
});

describe("IPC runtime selection", () => {
  test("prefers the real shell, then mock, then unavailable", async () => {
    const { selectIpcRuntime } = await import("./index");

    expect(selectIpcRuntime(true, true)).toBe("tauri");
    expect(selectIpcRuntime(true, false)).toBe("tauri");
    expect(selectIpcRuntime(false, true)).toBe("mock");
    expect(selectIpcRuntime(false, false)).toBe("unavailable");
  });

  test("installs the mock once in a browser dev build and serves commands", async () => {
    vi.resetModules();
    const ipc = await import("./index");

    expect(ipc.getIpcRuntime()).toBe("unavailable");
    await expect(ipc.initIpc()).resolves.toBe("mock");
    await expect(ipc.initIpc()).resolves.toBe("mock");
    expect(ipc.getIpcRuntime()).toBe("mock");

    const run = await ipc.runSampleRoundtrip({ label: "swarm", increment: 5 });
    expect(run.projection).toEqual({
      status: "current",
      label: "swarm",
      counter: 5,
      lastSeq: 2,
    });
  });

  test("keeps the real shell transport when Tauri marks the window", async () => {
    vi.resetModules();
    delete (globalThis as TauriScope).__TAURI_INTERNALS__;
    (globalThis as TauriScope).isTauri = true;
    const ipc = await import("./index");

    await expect(ipc.initIpc()).resolves.toBe("tauri");
    expect(ipc.getIpcRuntime()).toBe("tauri");
    expect((globalThis as TauriScope).__TAURI_INTERNALS__).toBeUndefined();
  });
});
