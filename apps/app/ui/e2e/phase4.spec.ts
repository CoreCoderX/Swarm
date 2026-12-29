import AxeBuilder from "@axe-core/playwright";
import { expect, test, type Locator, type Page } from "@playwright/test";

async function openApp(page: Page, path = "/search"): Promise<void> {
  await page.setViewportSize({ width: 1440, height: 1000 });
  await page.emulateMedia({ reducedMotion: "reduce" });
  await page.goto(path);
  await page.locator("[data-shell]").waitFor();
  await page.evaluate(async () => {
    await document.fonts.ready;
  });
}

function primaryNav(page: Page): Locator {
  return page.getByRole("navigation", { name: "Primary navigation" });
}

async function navigateTo(page: Page, name: "Torrents" | "Search" | "Settings"): Promise<void> {
  await primaryNav(page).getByRole("button", { name }).click();
}

function searchInput(page: Page): Locator {
  return page.getByRole("searchbox", { name: "Search query" });
}

function results(page: Page): Locator {
  return page.getByTestId("search-result");
}

function searchSection(page: Page): Locator {
  return page.getByTestId("settings-section-search");
}

async function openSettings(page: Page): Promise<Locator> {
  await openApp(page, "/settings");
  await expect(page.getByTestId("settings-loading")).toHaveCount(0);
  const section = searchSection(page);
  await expect(section).toBeVisible();
  return section;
}

async function saveSearchSettings(page: Page, section: Locator): Promise<void> {
  await section.getByRole("button", { name: "Save", exact: true }).click();
  await expect(page.getByTestId("settings-status-search")).toHaveText("Saved.");
}

async function enableTorrentsCsv(page: Page, section: Locator): Promise<void> {
  const toggle = section.getByRole("switch", { name: "Torrents-CSV" });
  await toggle.click();
  await expect(toggle).toHaveAttribute("aria-checked", "true");
  await saveSearchSettings(page, section);
}

interface OverflowReport {
  mainClientWidth: number;
  mainScrollWidth: number;
  documentClientWidth: number;
  documentScrollWidth: number;
  beyond: Array<{ tag: string; className: string; left: number; right: number }>;
}

async function measureOverflow(page: Page, rootSelector: string): Promise<OverflowReport> {
  return page.evaluate((selector) => {
    const main = document.querySelector(".shell__main");
    const root = document.querySelector(selector);
    if (!(main instanceof HTMLElement) || !(root instanceof HTMLElement)) {
      return {
        mainClientWidth: 0,
        mainScrollWidth: 1,
        documentClientWidth: 0,
        documentScrollWidth: 0,
        beyond: [{ tag: "missing", className: selector, left: 0, right: window.innerWidth + 1 }],
      };
    }
    const beyond = Array.from(root.querySelectorAll("*"))
      .map((element) => {
        const rect = element.getBoundingClientRect();
        return {
          tag: element.tagName.toLowerCase(),
          className: element.getAttribute("class") ?? "",
          left: rect.left,
          right: rect.right,
          width: rect.width,
        };
      })
      .filter(
        ({ left, right, width }) => width > 0 && (left < -0.5 || right > window.innerWidth + 0.5),
      )
      .map(({ tag, className, left, right }) => ({ tag, className, left, right }))
      .slice(0, 10);
    return {
      mainClientWidth: main.clientWidth,
      mainScrollWidth: main.scrollWidth,
      documentClientWidth: document.documentElement.clientWidth,
      documentScrollWidth: document.documentElement.scrollWidth,
      beyond,
    };
  }, rootSelector);
}

async function doubleTypescaleTokens(page: Page): Promise<void> {
  await page.evaluate(() => {
    const scaled = new Map<string, number>();
    for (const sheet of Array.from(document.styleSheets)) {
      let rules: CSSRuleList;
      try {
        rules = sheet.cssRules;
      } catch {
        continue;
      }
      for (const rule of Array.from(rules)) {
        if (!(rule instanceof CSSStyleRule)) {
          continue;
        }
        for (let index = 0; index < rule.style.length; index += 1) {
          const name = rule.style[index];
          if (name === undefined || !/^--md-sys-typescale-.*-(size|line-height)$/.test(name)) {
            continue;
          }
          const value = rule.style.getPropertyValue(name).trim();
          if (value.endsWith("px")) {
            scaled.set(name, Number.parseFloat(value) * 2);
          }
        }
      }
    }
    for (const [name, value] of scaled) {
      document.documentElement.style.setProperty(name, `${String(value)}px`);
    }
  });
}

test.describe("Phase 4 search screen", () => {
  test("searches Internet Archive by default and downloads a result into Torrents", async ({
    page,
  }) => {
    await openApp(page);
    await expect(page).toHaveTitle("Search - Swarm");
    await expect(page.getByRole("heading", { level: 1, name: "Search" })).toBeVisible();
    await expect(primaryNav(page).getByRole("button", { name: "Search" })).toHaveAttribute(
      "aria-current",
      "page",
    );
    await expect(page.getByTestId("search-idle")).toBeVisible();

    await searchInput(page).fill("ubuntu");
    await expect(page.getByTestId("search-summary")).toHaveText('3 results for "ubuntu"', {
      timeout: 5_000,
    });
    await expect(results(page)).toHaveCount(3);
    const first = results(page).first();
    await expect(first.locator("h2")).toHaveText("ubuntu - Public domain collection");
    await expect(first.getByTestId("search-result-providers")).toHaveText("Internet Archive");
    await expect(first).toContainText("Torrent file download");
    await expect(first).toContainText("1 GiB");
    await expect(first).toContainText("Seeders unknown");
    await expect(first).toContainText("2 days ago");
    await expect(page.getByTestId("search-health-internet_archive")).toHaveAttribute(
      "data-state",
      "ok",
    );
    await expect(page.getByTestId("search-health-torrents_csv")).toHaveAttribute(
      "data-state",
      "disabled",
    );
    await expect(page.getByTestId("search-torrents-csv-notice")).toHaveCount(0);
    await expect(page.getByRole("button", { name: /stream/i })).toHaveCount(0);

    const axe = await new AxeBuilder({ page }).analyze();
    expect(axe.violations).toEqual([]);

    const downloadButton = first.getByRole("button", {
      name: "Download ubuntu - Public domain collection",
    });
    await downloadButton.click();
    await expect(downloadButton).toContainText("Added");
    await expect(downloadButton).toBeDisabled();
    await expect(page.getByTestId("search-download-status")).toContainText(
      'Added "ubuntu - Public domain collection" to Torrents.',
    );

    await navigateTo(page, "Torrents");
    await expect(page).toHaveURL(/\/$/);
    const queueRow = page
      .getByRole("grid", { name: "Torrent queue" })
      .getByRole("gridcell", { name: "ubuntu - Public domain collection", exact: true });
    await expect(queueRow).toBeVisible();

    await queueRow.click();
    await page
      .getByRole("toolbar", { name: "Torrent actions" })
      .getByRole("button", { name: "Details", exact: true })
      .click();
    const sheet = page.getByRole("dialog", { name: "Torrent details" });
    await expect(sheet.locator("[data-details-sheet]")).toBeVisible();
    await expect(sheet.locator("[data-details-loading]")).toHaveCount(0);
    const webSeeds = sheet.locator("[data-web-seeds] [data-web-seed]");
    await expect(webSeeds).toHaveCount(2);
    await expect(webSeeds.nth(0)).toContainText("https://archive.org/download/");
    await expect(webSeeds.nth(0).locator("[data-web-seed-state]")).toHaveText("Downloading");
    await expect(webSeeds.nth(0).locator("[data-web-seed-bytes]")).toContainText("downloaded");
    await expect(webSeeds.nth(1)).toContainText("http://ia600203.us.archive.org/27/items/");
    await expect(webSeeds.nth(1).locator("[data-web-seed-state]")).toHaveText("Idle");
    await expect(webSeeds.nth(1).locator("[data-web-seed-bytes]")).toHaveText("0 B downloaded");
    await sheet.getByRole("button", { name: "Close torrent details" }).click();
  });

  test("enables Torrents-CSV with its notice and shows partial provider failures", async ({
    page,
  }) => {
    const section = await openSettings(page);
    const toggle = section.getByRole("switch", { name: "Torrents-CSV" });
    await expect(toggle).toHaveAttribute("aria-checked", "false");
    await expect(section.getByTestId("settings-search-torrents-csv-notice")).toHaveCount(0);
    await toggle.click();
    await expect(section.getByTestId("settings-search-torrents-csv-notice")).toBeVisible();
    await expect(section.getByTestId("settings-search-torrents-csv-notice")).toContainText(
      "third-party community service",
    );
    await saveSearchSettings(page, section);

    await navigateTo(page, "Search");
    await searchInput(page).fill("partial archive");
    const banner = page.getByTestId("search-failure-banner");
    await expect(banner).toBeVisible({ timeout: 5_000 });
    await expect(banner).toContainText("Some providers could not complete the search");
    await expect(page.getByTestId("search-failure-torrents_csv")).toHaveText(
      "Torrents-CSV: The search provider is rate limited. Try again later. Try again in 30 seconds.",
    );
    await expect(page.getByTestId("search-health-internet_archive")).toHaveAttribute(
      "data-state",
      "ok",
    );
    await expect(page.getByTestId("search-health-torrents_csv")).toHaveAttribute(
      "data-state",
      "failed",
    );
    await expect(page.getByTestId("search-health-torrents_csv")).not.toContainText("rate_limited");
    await expect(results(page)).toHaveCount(3);
    await expect(page.getByTestId("search-torrents-csv-notice")).toBeVisible();
    await expect(page.getByTestId("search-torrents-csv-notice")).toContainText(
      "Torrents-CSV results come from a third-party community service.",
    );
    await expect(page.getByTestId("search-summary")).toHaveText('3 results for "partial archive"');
  });

  test("shows empty, validation, unavailable, and recovery states", async ({ page }) => {
    await openApp(page);

    await searchInput(page).fill("empty shelf");
    await expect(page.getByTestId("search-empty")).toBeVisible({ timeout: 5_000 });
    await expect(page.getByTestId("search-empty")).toContainText("No results");
    await expect(page.getByTestId("search-empty")).toContainText(
      'No results for "empty shelf". Try a different query or enable more providers in Settings.',
    );

    await searchInput(page).fill("x".repeat(129));
    const error = page.getByTestId("search-error");
    await expect(error).toBeVisible({ timeout: 5_000 });
    await expect(error).toContainText("Search failed");
    await expect(error).toContainText("Value is too long.");
    await expect(error.getByRole("button", { name: "Retry" })).toBeVisible();

    await searchInput(page).fill("unavailable archive");
    await expect(error).toBeVisible({ timeout: 5_000 });
    await expect(error).toContainText("Search is not available right now.");

    await searchInput(page).fill("ubuntu");
    await expect(page.getByTestId("search-summary")).toHaveText('3 results for "ubuntu"', {
      timeout: 5_000,
    });
    await expect(error).toHaveCount(0);
  });

  test("renders hostile titles as escaped text with clamped wrapping", async ({ page }) => {
    await openApp(page);
    await page.evaluate(() => {
      (window as unknown as { __swarmSearchXss?: number }).__swarmSearchXss = undefined;
    });

    await searchInput(page).fill("hostile archive");
    await expect(results(page)).toHaveCount(4, { timeout: 5_000 });
    await expect(page.locator('[data-testid="search-result"] img')).toHaveCount(0);
    await expect(page.locator('[data-testid="search-result"] script')).toHaveCount(0);
    const hostile = results(page).filter({ hasText: "window.__swarmSearchXss" });
    await expect(hostile).toHaveCount(1);
    const title = hostile.locator("h2");
    await expect(title).toContainText('<img src=x onerror="window.__swarmSearchXss=1">');
    await expect(title).toContainText("<script>window.__swarmSearchXss=2</script>");
    await expect(title).toContainText("A".repeat(320));
    const style = await title.evaluate((element) => {
      const computed = getComputedStyle(element);
      return {
        overflowWrap: computed.overflowWrap,
        webkitLineClamp: computed.webkitLineClamp,
        overflow: computed.overflow,
      };
    });
    expect(style.overflowWrap).toBe("anywhere");
    expect(style.webkitLineClamp).toBe("3");
    expect(style.overflow).toBe("hidden");
    expect(
      await page.evaluate(
        () => (window as unknown as { __swarmSearchXss?: number }).__swarmSearchXss,
      ),
    ).toBeUndefined();

    const axe = await new AxeBuilder({ page }).analyze();
    expect(axe.violations).toEqual([]);
  });

  test("keeps Prowlarr and Torznab API keys write-only with connection tests", async ({ page }) => {
    const section = await openSettings(page);
    const prowlarr = section.getByTestId("settings-search-prowlarr");
    const torznab = section.getByTestId("settings-search-torznab");
    const prowlarrKeyInput = prowlarr.getByLabel("Prowlarr API key");
    const torznabKeyInput = torznab.getByLabel("Torznab API key (optional)");
    await expect(prowlarrKeyInput).toHaveAttribute("type", "password");
    await expect(torznabKeyInput).toHaveAttribute("type", "password");
    await expect(prowlarr.getByTestId("settings-search-prowlarr-key-indicator")).toHaveText(
      "No API key configured",
    );
    await expect(torznab.getByTestId("settings-search-torznab-key-indicator")).toHaveText(
      "No API key configured",
    );

    await prowlarr.getByRole("button", { name: "Test connection" }).click();
    await expect(prowlarr.getByTestId("settings-search-prowlarr-test-error")).toHaveText(
      "This field is required.",
    );

    await prowlarr.getByRole("switch", { name: "Prowlarr" }).click();
    await prowlarr.getByLabel("Prowlarr URL").fill("http://127.0.0.1:9696");
    await torznab.getByRole("switch", { name: "Torznab" }).click();
    await torznab.getByLabel("Torznab URL").fill("https://indexer.example.test/api");
    await saveSearchSettings(page, section);

    await prowlarr.getByRole("button", { name: "Test connection" }).click();
    await expect(prowlarr.getByTestId("settings-search-prowlarr-test-error")).toHaveText(
      "No API key is configured for this provider.",
    );

    await prowlarrKeyInput.fill(" bad");
    await prowlarr.getByRole("button", { name: "Save key" }).click();
    await expect(prowlarr).toContainText("Contains characters that are not allowed.");
    await expect(prowlarr.getByTestId("settings-search-prowlarr-key-indicator")).toHaveText(
      "No API key configured",
    );

    const prowlarrSecret = "prowlarr-secret-xyz-987";
    await prowlarrKeyInput.fill(prowlarrSecret);
    await prowlarr.getByRole("button", { name: "Save key" }).click();
    await expect(prowlarr.getByTestId("settings-search-prowlarr-key-status")).toHaveText(
      "API key saved.",
    );
    await expect(prowlarr.getByTestId("settings-search-prowlarr-key-indicator")).toHaveText(
      "API key configured",
    );
    await expect(prowlarrKeyInput).toHaveValue("");
    expect(await page.content()).not.toContain(prowlarrSecret);
    await expect(page.locator("body")).not.toContainText(prowlarrSecret);

    await prowlarr.getByRole("button", { name: "Test connection" }).click();
    await expect(prowlarr.getByTestId("settings-search-prowlarr-test")).toHaveText(
      "Connection OK: Prowlarr 1.0.0-mock",
    );

    await prowlarr.getByRole("button", { name: "Clear key" }).click();
    await expect(prowlarr.getByTestId("settings-search-prowlarr-key-indicator")).toHaveText(
      "No API key configured",
    );
    await expect(prowlarr.getByTestId("settings-search-prowlarr-key-status")).toHaveText(
      "API key cleared.",
    );
    await expect(prowlarr.getByRole("button", { name: "Clear key" })).toBeDisabled();

    await torznab.getByRole("button", { name: "Test connection" }).click();
    await expect(torznab.getByTestId("settings-search-torznab-test")).toHaveText(
      "Connection OK: Torznab 1.0.0-mock",
    );
    const torznabSecret = "torznab-secret-abc-654";
    await torznabKeyInput.fill(torznabSecret);
    await torznab.getByRole("button", { name: "Save key" }).click();
    await expect(torznab.getByTestId("settings-search-torznab-key-indicator")).toHaveText(
      "API key configured",
    );
    expect(await page.content()).not.toContain(torznabSecret);

    const axe = await new AxeBuilder({ page }).analyze();
    expect(axe.violations).toEqual([]);
  });

  test("shows the needs-setup state when every provider is disabled", async ({ page }) => {
    const section = await openSettings(page);
    await section.getByRole("switch", { name: "Internet Archive" }).click();
    await saveSearchSettings(page, section);

    await navigateTo(page, "Search");
    const needsSetup = page.getByTestId("search-needs-setup");
    await expect(needsSetup).toBeVisible();
    await expect(needsSetup).toContainText("No search providers are ready");
    await needsSetup.getByRole("button", { name: "Open search settings" }).click();
    await expect(page).toHaveURL(/\/settings$/);
  });

  test("dedupes shared infohashes, filters, sorts, and cancels in-flight searches", async ({
    page,
  }) => {
    const section = await openSettings(page);
    await enableTorrentsCsv(page, section);
    const torznab = section.getByTestId("settings-search-torznab");
    await torznab.getByRole("switch", { name: "Torznab" }).click();
    await torznab.getByLabel("Torznab URL").fill("https://indexer.example.test/api");
    await saveSearchSettings(page, section);

    await navigateTo(page, "Search");
    await searchInput(page).fill("ubuntu");
    await expect(page.getByTestId("search-summary")).toContainText('8 results for "ubuntu"', {
      timeout: 5_000,
    });
    await expect(results(page)).toHaveCount(8);

    const merged = results(page).filter({ hasText: "ubuntu Linux ISO image" });
    await expect(merged).toHaveCount(1);
    await expect(merged.getByTestId("search-result-providers")).toHaveText(
      "Torrents-CSV / Torznab",
    );

    const providerFilters = page.getByRole("group", { name: "Filter by provider" });
    await providerFilters.getByRole("button", { name: "Torrents-CSV" }).click();
    await expect(results(page)).toHaveCount(3);
    await expect(merged).toHaveCount(1);
    await expect(page.getByTestId("search-summary")).toHaveText('3 results for "ubuntu" (3 of 8)');

    await providerFilters.getByRole("button", { name: "Torznab" }).click();
    await expect(results(page)).toHaveCount(3);
    await expect(merged).toHaveCount(1);

    await providerFilters.getByRole("button", { name: "Internet Archive" }).click();
    await expect(results(page)).toHaveCount(3);
    await expect(results(page).first()).toHaveAttribute("data-provider", "internet_archive");

    await providerFilters.getByRole("button", { name: "All providers" }).click();
    await expect(results(page)).toHaveCount(8);

    const categoryFilters = page.getByRole("group", { name: "Filter by category" });
    await categoryFilters.getByRole("button", { name: "Audio" }).click();
    await expect(results(page)).toHaveCount(1);
    await expect(results(page).first().locator("h2")).toHaveText("ubuntu Torznab Audio collection");
    await categoryFilters.getByRole("button", { name: "All categories" }).click();
    await expect(results(page)).toHaveCount(8);

    const sort = page.getByRole("radiogroup", { name: "Sort results" });
    await sort.getByRole("radio", { name: "Seeders" }).check();
    await expect(results(page).first().locator("h2")).toHaveText("ubuntu Desktop live disc");
    await sort.getByRole("radio", { name: "Size" }).check();
    await expect(results(page).first().locator("h2")).toHaveText("ubuntu Linux ISO image");
    await sort.getByRole("radio", { name: "Newest" }).check();
    await expect(results(page).first().locator("h2")).toHaveText(
      "ubuntu - Public domain collection",
    );

    await searchInput(page).fill("slow archive");
    await expect(page.getByTestId("search-loading")).toBeVisible({ timeout: 5_000 });
    await expect(page.getByRole("progressbar", { name: "Searching..." })).toBeVisible();
    await page.getByRole("button", { name: "Cancel search" }).click();
    await expect(page.getByTestId("search-cancelled")).toHaveText("Search cancelled.");
    await expect(page.getByTestId("search-loading")).toHaveCount(0);
    await expect(results(page)).toHaveCount(0);
  });

  test("keeps compact search content within the viewport", async ({ page }) => {
    await page.setViewportSize({ width: 390, height: 844 });
    await page.emulateMedia({ reducedMotion: "reduce" });
    await page.goto("/search");
    await page.locator("[data-shell]").waitFor();
    await page.evaluate(async () => {
      await document.fonts.ready;
    });

    await searchInput(page).fill("ubuntu");
    await expect(results(page)).toHaveCount(3, { timeout: 5_000 });

    const layout = await page.evaluate(() => {
      const main = document.querySelector(".shell__main");
      const search = document.querySelector("[data-search]");
      if (!(main instanceof HTMLElement) || !(search instanceof HTMLElement)) {
        return {
          error: "search layout not found",
          mainClientWidth: 0,
          mainScrollWidth: 0,
          documentClientWidth: 0,
          documentScrollWidth: 0,
          viewportWidth: 0,
          resultsWidth: 0,
          searchWidth: 0,
          overflow: [],
        };
      }
      const overflow = Array.from(search.querySelectorAll("*"))
        .map((element) => {
          const rect = element.getBoundingClientRect();
          return {
            tag: element.tagName.toLowerCase(),
            className: element.getAttribute("class") ?? "",
            left: rect.left,
            right: rect.right,
          };
        })
        .filter(({ left, right }) => left < -0.5 || right > window.innerWidth + 0.5)
        .slice(0, 10);
      const rect = (selector: string): { width: number; left: number; right: number } | null => {
        const element = search.querySelector(selector);
        if (element === null) {
          return null;
        }
        const box = element.getBoundingClientRect();
        return { width: box.width, left: box.left, right: box.right };
      };
      return {
        error: null,
        mainClientWidth: main.clientWidth,
        mainScrollWidth: main.scrollWidth,
        documentClientWidth: document.documentElement.clientWidth,
        documentScrollWidth: document.documentElement.scrollWidth,
        viewportWidth: window.innerWidth,
        resultsWidth: rect('[data-testid="search-results"]')?.width ?? 0,
        searchWidth: search.getBoundingClientRect().width,
        overflow,
      };
    });

    expect(layout.error).toBeNull();
    expect(layout.mainScrollWidth).toBeLessThanOrEqual(layout.mainClientWidth);
    expect(layout.documentScrollWidth).toBeLessThanOrEqual(layout.documentClientWidth);
    expect(layout.overflow).toEqual([]);
    expect(layout.resultsWidth).toBeGreaterThan(0);
    expect(layout.resultsWidth).toBeLessThanOrEqual(layout.searchWidth);
    expect(layout.searchWidth).toBeLessThanOrEqual(layout.viewportWidth);

    const axe = await new AxeBuilder({ page }).analyze();
    expect(axe.violations).toEqual([]);
  });

  test("keeps compact settings content within the viewport", async ({ page }) => {
    await page.setViewportSize({ width: 390, height: 844 });
    await page.emulateMedia({ reducedMotion: "reduce" });
    await page.goto("/settings");
    await page.locator("[data-shell]").waitFor();
    await expect(page.getByTestId("settings-loading")).toHaveCount(0);
    await expect(searchSection(page)).toBeVisible();
    await page.evaluate(async () => {
      await document.fonts.ready;
    });

    const report = await measureOverflow(page, ".shell__main");
    expect(report.mainScrollWidth).toBeLessThanOrEqual(report.mainClientWidth);
    expect(report.documentScrollWidth).toBeLessThanOrEqual(report.documentClientWidth);
    expect(report.beyond).toEqual([]);

    const inputs = page.locator(".shell__main input");
    const inputCount = await inputs.count();
    expect(inputCount).toBeGreaterThan(0);
    for (const input of await inputs.all()) {
      const box = await input.boundingBox();
      if (box !== null) {
        expect(box.x).toBeGreaterThanOrEqual(-0.5);
        expect(box.x + box.width).toBeLessThanOrEqual(390.5);
      }
    }

    const axe = await new AxeBuilder({ page }).analyze();
    expect(axe.violations).toEqual([]);
  });

  test("keeps search and settings within the viewport at 200% text scale", async ({ page }) => {
    await openApp(page);
    await doubleTypescaleTokens(page);
    expect(await page.evaluate(() => getComputedStyle(document.body).fontSize)).toBe("32px");

    await searchInput(page).fill("ubuntu");
    await expect(results(page)).toHaveCount(3, { timeout: 5_000 });
    const searchReport = await measureOverflow(page, "[data-search]");
    expect(searchReport.mainScrollWidth).toBeLessThanOrEqual(searchReport.mainClientWidth);
    expect(searchReport.documentScrollWidth).toBeLessThanOrEqual(searchReport.documentClientWidth);
    expect(searchReport.beyond).toEqual([]);

    await navigateTo(page, "Settings");
    await expect(page.getByTestId("settings-loading")).toHaveCount(0);
    await expect(searchSection(page)).toBeVisible();
    const settingsReport = await measureOverflow(page, ".shell__main");
    expect(settingsReport.mainScrollWidth).toBeLessThanOrEqual(settingsReport.mainClientWidth);
    expect(settingsReport.documentScrollWidth).toBeLessThanOrEqual(
      settingsReport.documentClientWidth,
    );
    expect(settingsReport.beyond).toEqual([]);
  });
});
