// Tauri's mock IPC runtime expects a browser `window`. The IPC tests run in
// Node, which provides `crypto` on globalThis but no `window`, so alias it
// before any test installs the mock IPC.

const scope = globalThis as unknown as { window?: unknown };
if (scope.window === undefined) {
  scope.window = globalThis;
}
