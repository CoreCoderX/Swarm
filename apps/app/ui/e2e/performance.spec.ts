import { expect, test, type Page } from "@playwright/test";

test.describe.configure({ mode: "serial" });

async function openSyntheticList(page: Page): Promise<void> {
  await page.setViewportSize({ width: 1440, height: 1000 });
  await page.emulateMedia({ reducedMotion: "reduce" });
  await page.goto("/?syntheticTorrents=2000");
  await page.locator("[data-shell]").waitFor();
  await page.evaluate(async () => {
    await document.fonts.ready;
  });
}

interface ScrollMetrics {
  readonly sampleCount: number;
  readonly averageMs: number;
  readonly p95Ms: number;
  readonly maxMs: number;
  readonly rowsInDom: number;
  readonly scrolledDistance: number;
}

test("renders 2,000 synthetic torrents with a virtualized list that holds 60 fps while scrolling", async ({
  page,
}) => {
  await openSyntheticList(page);
  const grid = page.getByRole("grid", { name: "Torrent queue" });
  await expect(grid).toHaveAttribute("aria-rowcount", "2001");
  await expect(
    grid.getByRole("gridcell", { name: "ubuntu-24.04.1-desktop-amd64.iso (1)", exact: true }),
  ).toBeVisible();
  expect(await grid.locator(".data-table__row").count()).toBeLessThan(40);
  await expect(page.locator("[data-stat=total]")).toHaveText("2,000");

  const metrics = await page.evaluate(async (): Promise<ScrollMetrics> => {
    const viewport = document.querySelector<HTMLElement>(
      "[data-torrents-table] .data-table__viewport",
    );
    if (viewport === null) {
      throw new Error("missing torrent table viewport");
    }
    const nextFrame = (): Promise<number> =>
      new Promise((resolve) => {
        requestAnimationFrame((now) => {
          resolve(now);
        });
      });

    // Warm up one frame so the first interval is not measured.
    await nextFrame();
    const frames: number[] = [];
    let previous = await nextFrame();
    let running = true;
    const measure = (now: number): void => {
      frames.push(now - previous);
      previous = now;
      if (running) {
        requestAnimationFrame(measure);
      }
    };
    requestAnimationFrame(measure);

    const start = performance.now();
    const initialScroll = viewport.scrollTop;
    let direction = 1;
    while (performance.now() - start < 2000) {
      await nextFrame();
      viewport.scrollTop += direction * 320;
      if (viewport.scrollTop + viewport.clientHeight >= viewport.scrollHeight - 2) {
        direction = -1;
      }
      if (viewport.scrollTop <= 0) {
        direction = 1;
      }
    }
    running = false;
    await nextFrame();

    const sorted = [...frames].sort((left, right) => left - right);
    const sum = frames.reduce((total, value) => total + value, 0);
    return {
      sampleCount: frames.length,
      averageMs: sum / Math.max(1, frames.length),
      p95Ms: sorted[Math.floor(sorted.length * 0.95)] ?? 0,
      maxMs: sorted[sorted.length - 1] ?? 0,
      rowsInDom: document.querySelectorAll(".data-table__row").length,
      scrolledDistance: Math.abs(viewport.scrollTop - initialScroll),
    };
  });
  test.info().annotations.push({ type: "scroll-perf", description: JSON.stringify(metrics) });
  process.stdout.write(`scroll-perf ${JSON.stringify(metrics)}\n`);

  expect(metrics.sampleCount).toBeGreaterThanOrEqual(60);
  expect(metrics.rowsInDom).toBeLessThan(40);
  expect(metrics.scrolledDistance).toBeGreaterThan(200);
  // 60 fps is a 16.67 ms frame budget. Allow a small scheduling margin while
  // keeping the bar close to 60 fps so regressions to layout thrashing fail.
  expect(metrics.averageMs).toBeLessThanOrEqual(17.5);
  expect(metrics.p95Ms).toBeLessThanOrEqual(21);
});

interface StatsFrameMetrics {
  readonly sampleCount: number;
  readonly averageMs: number;
  readonly p95Ms: number;
  readonly maxMs: number;
  readonly updatesObserved: number;
  readonly rowsInDom: number;
  readonly changedAfterBaseline: boolean;
}

test("keeps frames within budget while coalesced stats updates tick", async ({ page }) => {
  await openSyntheticList(page);
  const grid = page.getByRole("grid", { name: "Torrent queue" });
  await expect(grid).toHaveAttribute("aria-rowcount", "2001");
  await expect(page.locator("[data-stat=total]")).toHaveText("2,000");

  const metrics = await page.evaluate(async (): Promise<StatsFrameMetrics> => {
    const body = document.querySelector<HTMLElement>("[data-torrents-table] .data-table__body");
    if (body === null) {
      throw new Error("missing torrent table body");
    }
    const nextFrame = (): Promise<number> =>
      new Promise((resolve) => {
        requestAnimationFrame((now) => {
          resolve(now);
        });
      });
    const speedSnapshot = (): string =>
      Array.from(body.querySelectorAll(".data-table__row [data-cell-col='4']"))
        .map((cell) => cell.textContent ?? "")
        .join("|");
    const waitForUpdate = async (previous: string): Promise<string> => {
      const deadline = performance.now() + 3000;
      while (performance.now() < deadline) {
        await nextFrame();
        const current = speedSnapshot();
        if (current !== previous) {
          return current;
        }
      }
      throw new Error("stats update did not arrive");
    };

    // Let two coalesced ticks land before measuring so initial subscription
    // and snapshot rendering are excluded from the frame budget.
    let baseline = speedSnapshot();
    baseline = await waitForUpdate(baseline);
    baseline = await waitForUpdate(baseline);

    let mutationBatches = 0;
    const observer = new MutationObserver((records) => {
      if (records.length > 0) {
        mutationBatches += 1;
      }
    });
    observer.observe(body, { subtree: true, childList: true, characterData: true });

    await nextFrame();
    const frames: number[] = [];
    let previous = await nextFrame();
    let running = true;
    const measure = (now: number): void => {
      frames.push(now - previous);
      previous = now;
      if (running) {
        requestAnimationFrame(measure);
      }
    };
    requestAnimationFrame(measure);
    const started = performance.now();
    while (performance.now() - started < 4200) {
      await nextFrame();
    }
    running = false;
    await nextFrame();
    observer.disconnect();

    const changedAfterBaseline = speedSnapshot() !== baseline;
    const sorted = [...frames].sort((left, right) => left - right);
    const sum = frames.reduce((total, value) => total + value, 0);
    return {
      sampleCount: frames.length,
      averageMs: sum / Math.max(1, frames.length),
      p95Ms: sorted[Math.floor(sorted.length * 0.95)] ?? 0,
      maxMs: sorted[sorted.length - 1] ?? 0,
      updatesObserved: mutationBatches,
      rowsInDom: document.querySelectorAll(".data-table__row").length,
      changedAfterBaseline,
    };
  });
  test.info().annotations.push({
    type: "stats-frame-perf",
    description: JSON.stringify(metrics),
  });
  process.stdout.write(`stats-frame-perf ${JSON.stringify(metrics)}\n`);

  expect(metrics.changedAfterBaseline).toBe(true);
  expect(metrics.sampleCount).toBeGreaterThanOrEqual(120);
  expect(metrics.updatesObserved).toBeGreaterThanOrEqual(3);
  expect(metrics.rowsInDom).toBeLessThan(40);
  // Coalesced stats updates arrive at most 4 times per second. Their render
  // work must never push an individual frame past the 32 ms budget.
  expect(metrics.averageMs).toBeLessThanOrEqual(17.5);
  expect(metrics.p95Ms).toBeLessThanOrEqual(21);
  expect(metrics.maxMs).toBeLessThanOrEqual(32);
});

test("search, filters, and selection stay fast and correct with 2,000 synthetic torrents", async ({
  page,
}) => {
  await openSyntheticList(page);
  const grid = page.getByRole("grid", { name: "Torrent queue" });
  await expect(grid).toHaveAttribute("aria-rowcount", "2001");

  const filterMs = await page.evaluate(async () => {
    const input = document.querySelector<HTMLInputElement>(
      "input[type='search'], input[aria-label='Search torrents']",
    );
    if (input === null) {
      throw new Error("missing search input");
    }
    const nextFrame = (): Promise<number> =>
      new Promise((resolve) => {
        requestAnimationFrame((now) => {
          resolve(now);
        });
      });
    const started = performance.now();
    input.value = "Sintel";
    input.dispatchEvent(new Event("input", { bubbles: true }));
    await nextFrame();
    await nextFrame();
    return performance.now() - started;
  });
  test.info().annotations.push({ type: "search-filter-ms", description: String(filterMs) });
  process.stdout.write(`search-filter-perf ${JSON.stringify({ filterMs })}\n`);
  await expect(grid).toHaveAttribute("aria-rowcount", "201");
  await expect(
    grid.getByRole("gridcell", { name: "Sintel (2010) 1080p (8)", exact: true }),
  ).toBeVisible();
  expect(filterMs).toBeLessThan(150);

  await page.getByRole("button", { name: "Clear search" }).click();
  await expect(grid).toHaveAttribute("aria-rowcount", "2001");

  const filters = page.getByRole("group", { name: "Filter torrents" });
  await filters.getByRole("button", { name: "Paused" }).click();
  const pausedCount = await grid.getAttribute("aria-rowcount");
  expect(Number(pausedCount)).toBeGreaterThan(100);
  expect(Number(pausedCount)).toBeLessThan(600);
  await filters.getByRole("button", { name: "All" }).click();
  await expect(grid).toHaveAttribute("aria-rowcount", "2001");

  // Scroll far down the list and select a deep row; double-click opens details.
  const viewport = page.locator("[data-torrents-table] .data-table__viewport");
  await viewport.evaluate((element) => {
    element.scrollTop = 1_500 * 44;
  });
  const deepRow = grid.locator('.data-table__row[aria-rowindex="1502"]');
  await expect(deepRow).toBeVisible();
  const deepName = deepRow.locator(".data-table__cell[data-cell-col='0']");
  const deepText = await deepName.textContent();
  expect(deepText).not.toBeNull();
  await deepName.click();
  await expect(page.locator("[data-selection-label]")).toHaveText(
    `Selected torrent: ${deepText ?? ""}`,
  );
  await expect(deepRow).toHaveAttribute("aria-selected", "true");
  await deepRow.dblclick();
  const sheet = page.getByRole("dialog", { name: "Torrent details" });
  await expect(sheet.locator("[data-details-sheet]")).toBeVisible();
  await expect(sheet.locator("[data-details-loading]")).toHaveCount(0);
  await expect(sheet.locator("[data-detail-hash]")).toHaveText(/^[0-9a-f]{40}$/u);
  await sheet.getByRole("button", { name: "Close torrent details" }).click();

  // Let one coalesced update tick land and verify the list is still virtualized.
  await page.waitForTimeout(1500);
  expect(await grid.locator(".data-table__row").count()).toBeLessThan(40);
  await expect(grid).toHaveAttribute("aria-rowcount", "2001");
});
