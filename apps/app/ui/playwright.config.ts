import { defineConfig, devices } from "@playwright/test";

// Gallery e2e runs against the Vite dev server in the browser, which uses the
// dev-only mock IPC (no Tauri runtime present). Visual baselines are rendered
// with Chromium and reduced motion so spring animations settle deterministically.
// PLAYWRIGHT_CHANNEL=chrome lets a workstation reuse an installed browser; CI
// downloads Playwright's pinned Chromium instead.
const channel = process.env.PLAYWRIGHT_CHANNEL;
const browserUse =
  channel === undefined
    ? { ...devices["Desktop Chrome"], viewport: { width: 1280, height: 900 } }
    : { ...devices["Desktop Chrome"], channel, viewport: { width: 1280, height: 900 } };

export default defineConfig({
  testDir: "./e2e",
  fullyParallel: true,
  forbidOnly: Boolean(process.env.CI),
  retries: process.env.CI ? 1 : 0,
  reporter: [["list"]],
  timeout: 60_000,
  use: {
    baseURL: "http://127.0.0.1:1420",
    trace: "retain-on-failure",
  },
  expect: {
    toHaveScreenshot: {
      animations: "disabled",
      caret: "hide",
      maxDiffPixelRatio: 0.01,
    },
  },
  // The performance project is invoked separately (`test:e2e` runs it after
  // the functional project) with a single worker so frame pacing is measured
  // without other browsers competing for CPU on CI runners.
  projects: [
    {
      name: "chromium",
      use: browserUse,
      testIgnore: /performance\.spec\.ts/,
    },
    {
      name: "performance",
      use: browserUse,
      testMatch: /performance\.spec\.ts/,
      workers: 1,
    },
  ],
  webServer: {
    command: "pnpm dev",
    url: "http://127.0.0.1:1420/gallery",
    reuseExistingServer: !process.env.CI,
    timeout: 120_000,
  },
});
