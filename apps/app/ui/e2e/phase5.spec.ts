import { readFileSync } from "node:fs";

import AxeBuilder from "@axe-core/playwright";
import { expect, test, type Locator, type Page } from "@playwright/test";

const HASH_EPISODES = "a".repeat(40);
const HASH_BROKEN = "b".repeat(40);
const LOOPBACK_ORIGIN = "http://127.0.0.1:47831";
const APP_ORIGIN = "http://127.0.0.1:1420";

// Synthetic 3.02 s VP8/Vorbis sample generated with ffmpeg; committed so the
// browser plays real media bytes without touching the network or repo assets.
const tinyWebm = readFileSync(new URL("./fixtures/tiny.webm", import.meta.url));
const SIDECAR_VTT = [
  "WEBVTT",
  "",
  "00:00:00.000 --> 00:00:02.000",
  "Synthetic subtitle cue",
  "",
].join("\n");

interface LoopbackRoutes {
  streamRequests(): number;
  subtitleRequests(): number;
}

async function openApp(page: Page, path = "/"): Promise<void> {
  await page.setViewportSize({ width: 1440, height: 1000 });
  await page.emulateMedia({ reducedMotion: "reduce" });
  await page.goto(path);
  await page.locator("[data-shell]").waitFor();
  await page.evaluate(async () => {
    await document.fonts.ready;
  });
}

function queue(page: Page): Locator {
  return page.getByRole("grid", { name: "Torrent queue" });
}

function toolbar(page: Page): Locator {
  return page.getByRole("toolbar", { name: "Torrent actions" });
}

function mockTorrentMarker(options: {
  hash: string;
  name: string;
  files: readonly { path: string; length: number }[];
}): Buffer {
  const payload = {
    mock: "swarm-created-torrent",
    infoHash: options.hash,
    name: options.name,
    totalBytes: options.files.reduce((sum, file) => sum + file.length, 0),
    trackers: ["udp://tracker.example.org:6969/announce"],
    files: options.files,
  };
  return Buffer.from(JSON.stringify(payload), "utf8");
}

async function addMockTorrent(
  page: Page,
  options: {
    hash: string;
    name: string;
    files: readonly { path: string; length: number }[];
  },
): Promise<void> {
  await page.getByRole("button", { name: "Add torrent" }).click();
  const dialog = page.getByRole("dialog", { name: "Add torrent" });
  await dialog.locator('input[type="file"]').setInputFiles({
    name: `${options.name}.torrent`,
    mimeType: "application/x-bittorrent",
    buffer: mockTorrentMarker(options),
  });
  await expect(dialog.locator("[data-selected-file]")).toContainText(`${options.name}.torrent`);
  await dialog.getByLabel("Save to").fill("/home/demo/Phase5");
  await dialog.getByRole("button", { name: "Preview" }).click();
  await expect(dialog.locator("[data-preview-name]")).toHaveText(options.name);
  await dialog.getByRole("button", { name: "Add torrent", exact: true }).click();
  await expect(dialog).toBeHidden();
  await expect(
    queue(page).getByRole("gridcell", { name: options.name, exact: true }),
  ).toBeVisible();
}

async function openPlayback(page: Page, torrentName: string, filePath: string): Promise<Locator> {
  await queue(page).getByRole("gridcell", { name: torrentName, exact: true }).click();
  await toolbar(page).getByRole("button", { name: "Details", exact: true }).click();
  const details = page.getByRole("dialog", { name: "Torrent details" });
  await expect(details.locator("[data-details-sheet]")).toBeVisible();
  await expect(details.locator("[data-details-loading]")).toHaveCount(0);
  await details.getByRole("tab", { name: "Files" }).click();
  await details.getByRole("button", { name: `Play ${filePath}`, exact: true }).click();
  return details;
}

const CORS_HEADERS: Record<string, string> = {
  "Access-Control-Allow-Origin": APP_ORIGIN,
  "Access-Control-Allow-Methods": "GET, HEAD, OPTIONS",
  "Access-Control-Allow-Headers": "Range",
  "Access-Control-Expose-Headers": "Accept-Ranges, Content-Length, Content-Range",
  Vary: "Origin, Range",
};

function rangeSlice(total: number, header: string): { start: number; end: number } | null {
  const match = /^bytes=(\d*)-(\d*)$/u.exec(header.trim());
  if (match === null) {
    return null;
  }
  const rawStart = match[1] ?? "";
  const rawEnd = match[2] ?? "";
  if (rawStart === "" && rawEnd === "") {
    return null;
  }
  if (rawStart === "") {
    const suffix = Number.parseInt(rawEnd, 10);
    if (!Number.isFinite(suffix) || suffix <= 0) {
      return null;
    }
    return { start: Math.max(0, total - suffix), end: total - 1 };
  }
  const start = Number.parseInt(rawStart, 10);
  const end = rawEnd === "" ? total - 1 : Number.parseInt(rawEnd, 10);
  if (!Number.isFinite(start) || !Number.isFinite(end) || start > end || start >= total) {
    return null;
  }
  return { start, end: Math.min(end, total - 1) };
}

async function routeLoopback(
  page: Page,
  options: { broken?: boolean } = {},
): Promise<LoopbackRoutes> {
  let streams = 0;
  let subtitles = 0;
  await page.route(`${LOOPBACK_ORIGIN}/**`, async (route) => {
    const request = route.request();
    const cors = CORS_HEADERS;
    if (request.method() === "OPTIONS") {
      await route.fulfill({ status: 204, headers: cors, body: "" });
      return;
    }
    const url = new URL(request.url());
    if (url.pathname.startsWith("/subtitle/")) {
      subtitles += 1;
      await route.fulfill({
        status: 200,
        headers: {
          ...cors,
          "Cache-Control": "no-store",
          "Content-Type": "text/vtt; charset=utf-8",
        },
        body: SIDECAR_VTT,
      });
      return;
    }
    streams += 1;
    if (options.broken === true) {
      await route.fulfill({
        status: 200,
        headers: {
          ...cors,
          "Cache-Control": "no-store",
          "Content-Type": "video/webm",
        },
        body: Buffer.from("this is not a playable media stream", "utf8"),
      });
      return;
    }
    const total = tinyWebm.length;
    const range = request.headers()["range"];
    if (range !== undefined) {
      const slice = rangeSlice(total, range);
      if (slice === null) {
        await route.fulfill({
          status: 416,
          headers: { ...cors, "Content-Range": `bytes */${total}` },
          body: "",
        });
        return;
      }
      const chunk = tinyWebm.subarray(slice.start, slice.end + 1);
      await route.fulfill({
        status: 206,
        headers: {
          ...cors,
          "Accept-Ranges": "bytes",
          "Cache-Control": "no-store",
          "Content-Length": String(chunk.length),
          "Content-Range": `bytes ${slice.start}-${slice.end}/${total}`,
          "Content-Type": "video/webm",
        },
        body: chunk,
      });
      return;
    }
    await route.fulfill({
      status: 200,
      headers: {
        ...cors,
        "Accept-Ranges": "bytes",
        "Cache-Control": "no-store",
        "Content-Length": String(total),
        "Content-Type": "video/webm",
      },
      body: tinyWebm,
    });
  });
  return {
    streamRequests: () => streams,
    subtitleRequests: () => subtitles,
  };
}

test.use({ launchOptions: { args: ["--autoplay-policy=no-user-gesture-required"] } });

test.describe("phase 5 playback overlay", () => {
  test("streams an incomplete torrent file, switches subtitles, resumes, and autoplays the next episode", async ({
    page,
  }) => {
    const routes = await routeLoopback(page);
    await openApp(page);
    await addMockTorrent(page, {
      hash: HASH_EPISODES,
      name: "Phase 5 Sample",
      files: [
        { path: "Phase 5 Sample/episode-01.en.srt", length: SIDECAR_VTT.length },
        { path: "Phase 5 Sample/episode-01.webm", length: 20 * 1024 * 1024 },
        { path: "Phase 5 Sample/episode-02.webm", length: 4 * 1024 * 1024 },
      ],
    });

    // Wait for the mock download to advance past the first piece so the
    // sidecar is complete while the video is still downloading.
    const row = queue(page)
      .getByRole("row")
      .filter({ has: page.getByRole("gridcell", { name: "Phase 5 Sample", exact: true }) });
    const progressCell = row.locator("[data-cell-col='2']");
    await expect
      .poll(async () =>
        Number.parseFloat(((await progressCell.textContent()) ?? "0").replace(/[^\d.]/gu, "")),
      )
      .toBeGreaterThan(0);
    await expect(row.getByRole("gridcell", { name: "Downloading", exact: true })).toBeVisible();

    await openPlayback(page, "Phase 5 Sample", "Phase 5 Sample/episode-01.webm");
    const player = page.getByRole("dialog", { name: "episode-01.webm" });
    const body = player.locator("[data-player-backend]");
    await expect(body).toHaveAttribute("data-player-backend", "tier1");
    await expect(body).toHaveAttribute("data-player-status", "playing", { timeout: 10_000 });
    const video = player.locator("video");
    await expect(video).toHaveJSProperty("paused", false);
    await expect(body).toContainText("Streaming from peers");
    await expect(player.getByRole("progressbar", { name: "File availability" })).toBeVisible();
    expect(routes.streamRequests()).toBeGreaterThan(0);

    // Sidecar subtitles are offered, can be enabled, and fetch the VTT track.
    await player.getByRole("button", { name: "Subtitles", exact: true }).click();
    const subtitleMenu = page.getByRole("menu", { name: "Subtitles" });
    const sidecarItem = subtitleMenu.getByRole("menuitemradio", { name: "en", exact: true });
    await expect(sidecarItem).toBeVisible();
    await sidecarItem.click();
    await expect(page.getByRole("menu", { name: "Subtitles" })).toHaveCount(0);
    await expect
      .poll(async () =>
        video.locator("track").evaluate((element) => (element as HTMLTrackElement).track.mode),
      )
      .toBe("showing");
    await expect.poll(() => routes.subtitleRequests()).toBeGreaterThan(0);

    // Pause, inspect accessibility, then close and reopen to verify resume.
    await expect
      .poll(async () => video.evaluate((element) => (element as HTMLVideoElement).currentTime))
      .toBeGreaterThan(0.4);
    await player.getByRole("button", { name: "Pause", exact: true }).click();
    await expect(body).toHaveAttribute("data-player-status", "paused");
    await expect(video).toHaveJSProperty("paused", true);
    // The video pause event reports telemetry after the pause control returns,
    // so wait for the snapshot position to converge instead of racing it.
    const seekSlider = player.getByRole("slider", { name: "Seek position" });
    await expect.poll(async () => Number(await seekSlider.inputValue())).toBeGreaterThan(400);
    const pausedMs = Number(await seekSlider.inputValue());
    expect(pausedMs).toBeGreaterThan(400);
    const axe = await new AxeBuilder({ page }).analyze();
    expect(axe.violations).toEqual([]);

    await player.getByRole("button", { name: "Close player" }).click();
    await expect(page.locator("[data-player-backend]")).toHaveCount(0);

    const details = page.getByRole("dialog", { name: "Torrent details" });
    await details.getByRole("button", { name: "Play Phase 5 Sample/episode-01.webm" }).click();
    const reopened = page.getByRole("dialog", { name: "episode-01.webm" });
    await expect(reopened.locator("[data-player-backend]")).toHaveAttribute(
      "data-player-status",
      "playing",
      { timeout: 10_000 },
    );
    const reopenedVideo = reopened.locator("video");
    await expect
      .poll(async () =>
        reopenedVideo.evaluate((element) => (element as HTMLVideoElement).currentTime),
      )
      .toBeGreaterThan(pausedMs / 1000 - 0.15);

    // Reaching the end advances to the next playlist entry with autoplay.
    const second = page.getByRole("dialog", { name: "episode-02.webm" });
    await expect(second).toBeVisible({ timeout: 15_000 });
    const secondBody = second.locator("[data-player-backend]");
    await expect(secondBody).toHaveAttribute("data-player-status", "playing", { timeout: 10_000 });
    await expect(second.getByRole("button", { name: "Previous episode" })).toBeEnabled();
    await expect(second.getByRole("button", { name: "Next episode" })).toBeDisabled();
  });

  test("shows a localized error fallback and external handoff without closing the player", async ({
    page,
  }) => {
    await routeLoopback(page, { broken: true });
    await openApp(page);
    await addMockTorrent(page, {
      hash: HASH_BROKEN,
      name: "Broken Sample",
      files: [{ path: "Broken Sample/broken.webm", length: 1024 * 1024 }],
    });
    await openPlayback(page, "Broken Sample", "Broken Sample/broken.webm");
    const player = page.getByRole("dialog", { name: "broken.webm" });
    const body = player.locator("[data-player-backend]");
    await expect(body).toHaveAttribute("data-player-status", "error", { timeout: 10_000 });
    const alert = player.getByRole("alert");
    await expect(alert).toContainText("Built-in playback unavailable");
    await expect(alert).toContainText("Try opening it externally.");
    await expect(player.getByRole("button", { name: "Open externally" })).toBeEnabled();

    await player.getByRole("button", { name: "Open externally" }).click();
    await expect(player.getByText("Opened in an external player.")).toBeVisible();
    await expect(body).toHaveAttribute("data-player-status", "error");
    const axe = await new AxeBuilder({ page }).analyze();
    expect(axe.violations).toEqual([]);
  });
});
