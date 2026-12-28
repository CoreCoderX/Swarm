// The Tauri shell embeds the UI as static files; there is no server runtime, so
// every route renders on the client (TASK.md D7).

import { initIpc } from "#lib/ipc/index.ts";

export const ssr = false;

// Resolve the IPC transport before the first screen mounts: the real shell
// inside Tauri, or the dev-only mock in a browser during development and
// Playwright runs.
export async function load(): Promise<Record<string, never>> {
  await initIpc();
  return {};
}
