import AxeBuilder from "@axe-core/playwright";
import { expect, test, type Locator, type Page } from "@playwright/test";

type Theme = "light" | "dark" | "amoled";
type Density = "comfortable" | "compact";
type Direction = "ltr" | "rtl";

interface Appearance {
  theme?: Theme;
  density?: Density;
  dir?: Direction;
}

const SECTIONS = ["foundations", "actions", "inputs", "overlays", "layout", "data"] as const;

async function openGallery(page: Page, appearance: Appearance = {}): Promise<void> {
  const params = new URLSearchParams();
  if (appearance.theme !== undefined) params.set("theme", appearance.theme);
  if (appearance.density !== undefined) params.set("density", appearance.density);
  if (appearance.dir !== undefined) params.set("dir", appearance.dir);
  await page.emulateMedia({ reducedMotion: "reduce" });
  await page.goto(`/gallery?${params.toString()}`);
  await page.locator("[data-gallery-root]").waitFor();
  await page.evaluate(async () => {
    await document.fonts.ready;
  });
}

function section(page: Page, name: (typeof SECTIONS)[number]): Locator {
  return page.locator(`[data-gallery-section="${name}"]`);
}

test.describe("component gallery accessibility", () => {
  const combinations: readonly (Appearance & { name: string })[] = [
    { name: "light comfortable ltr", theme: "light", density: "comfortable", dir: "ltr" },
    { name: "dark compact rtl", theme: "dark", density: "compact", dir: "rtl" },
    { name: "amoled comfortable rtl", theme: "amoled", density: "comfortable", dir: "rtl" },
  ];

  for (const combination of combinations) {
    test(`axe: ${combination.name}`, async ({ page }) => {
      await openGallery(page, combination);
      const results = await new AxeBuilder({ page }).analyze();
      expect(results.violations).toEqual([]);
    });
  }

  test("axe: open dialog inside the overlay stage", async ({ page }) => {
    await openGallery(page, { theme: "dark", density: "comfortable", dir: "rtl" });
    const modals = page.locator('[data-gallery-component="modals"]');
    await modals.getByRole("button", { name: "Dialog", exact: true }).click();
    await expect(page.getByRole("dialog", { name: "Remove torrent?" })).toBeVisible();
    const results = await new AxeBuilder({ page }).analyze();
    expect(results.violations).toEqual([]);
  });
});

test.describe("component gallery visual baselines", () => {
  for (const name of SECTIONS) {
    test(`${name}: light comfortable ltr`, async ({ page }) => {
      await openGallery(page, { theme: "light", density: "comfortable", dir: "ltr" });
      await expect(section(page, name)).toHaveScreenshot(`${name}-light-comfortable.png`, {
        animations: "disabled",
      });
    });
  }

  test("page: dark compact rtl", async ({ page }) => {
    await openGallery(page, { theme: "dark", density: "compact", dir: "rtl" });
    await expect(page.locator("[data-gallery-root]")).toHaveScreenshot(
      "page-dark-compact-rtl.png",
      {
        animations: "disabled",
        maxDiffPixelRatio: 0.02,
      },
    );
  });

  test("page: amoled comfortable rtl", async ({ page }) => {
    await openGallery(page, { theme: "amoled", density: "comfortable", dir: "rtl" });
    await expect(page.locator("[data-gallery-root]")).toHaveScreenshot("page-amoled-rtl.png", {
      animations: "disabled",
      maxDiffPixelRatio: 0.02,
    });
  });
});

test.describe("component gallery interactions", () => {
  test("actions and inputs announce selection changes", async ({ page }) => {
    await openGallery(page, { theme: "light", density: "comfortable", dir: "ltr" });
    const actionsStatus = page.locator('[data-gallery-section="actions"] > .gallery-status');
    await section(page, "actions").getByRole("button", { name: "Open torrent" }).first().click();
    await expect(actionsStatus).toHaveText("Last action: Open torrent");

    const buttonGroups = page.locator('[data-gallery-component="button-groups"]');
    const filter = buttonGroups.getByRole("group", { name: "Filter torrents" });
    await filter.getByRole("button", { name: "Downloading" }).click();
    await expect(buttonGroups).toContainText("Selected filter: Downloading");
    await filter.getByRole("button", { name: "Seeding" }).click();
    await expect(buttonGroups).toContainText("Selected filter: Seeding");
    const columns = buttonGroups.getByRole("group", { name: "Visible columns" });
    await columns.getByRole("button", { name: "Progress" }).click();
    await expect(buttonGroups).toContainText("Visible columns: Name, Size, Progress");

    const searchPanel = page.locator('[data-gallery-component="search-bars"]');
    const populated = searchPanel.getByRole("search").nth(1);
    const searchInput = populated.getByRole("searchbox");
    await searchInput.fill("debian-12.7");
    await searchInput.press("Enter");
    await expect(searchPanel.getByRole("status")).toHaveText("Search submitted: debian-12.7");
    await populated.getByRole("button", { name: "Clear search" }).click();
    await expect(searchInput).toHaveValue("");
  });

  test("radio, switch, and checkbox controls toggle state", async ({ page }) => {
    await openGallery(page);
    const switches = page.locator('[data-gallery-component="switches"]');
    const wifi = switches.getByRole("switch", { name: "Connect only on Wi-Fi" });
    await expect(wifi).toHaveAttribute("aria-checked", "false");
    await wifi.click();
    await expect(wifi).toHaveAttribute("aria-checked", "true");

    const radios = page.locator('[data-gallery-component="radio-groups"]');
    await radios.getByRole("radio", { name: "Video only" }).check();
    await expect(radios).toContainText("Download selection: Video only");
    await radios.getByRole("radio", { name: "Video only" }).press("ArrowDown");
    await expect(radios.getByRole("radio", { name: "None (metadata only)" })).toBeChecked();

    const checkboxes = page.locator('[data-gallery-component="checkboxes"]');
    const all = checkboxes.getByRole("checkbox", { name: "All files" });
    await expect(all).toHaveJSProperty("indeterminate", true);
    await all.click();
    await expect(all).toBeChecked();
    await expect(checkboxes.getByRole("checkbox", { name: "Notify when finished" })).toBeChecked();
  });

  test("tabs use roving focus and skip disabled tabs", async ({ page }) => {
    await openGallery(page);
    const primary = section(page, "inputs").getByRole("tablist").first();
    const files = primary.getByRole("tab", { name: "Files" });
    await files.click();
    await expect(files).toHaveAttribute("aria-selected", "true");
    await expect(page.locator("#gallery-tabs-primary-panel-files")).toContainText(
      "lists every file in the torrent",
    );

    await files.press("ArrowRight");
    const peers = primary.getByRole("tab", { name: "Peers" });
    await expect(peers).toBeFocused();
    await expect(peers).toHaveAttribute("aria-selected", "true");

    await peers.press("ArrowRight");
    const general = primary.getByRole("tab", { name: "General" });
    await expect(general).toBeFocused();
    await expect(general).toHaveAttribute("aria-selected", "true");
    await expect(primary.getByRole("tab", { name: "Trackers" })).toBeDisabled();
  });

  test("dialog previews trap focus and restore it on Escape", async ({ page }) => {
    await openGallery(page, { theme: "dark", density: "compact", dir: "rtl" });
    const modals = page.locator('[data-gallery-component="modals"]');
    const chip = modals.getByRole("button", { name: "Dialog", exact: true });
    await chip.click();
    const dialog = page.getByRole("dialog", { name: "Remove torrent?" });
    await expect(dialog).toBeVisible();
    await expect(dialog.getByRole("button", { name: "Close overlay" })).toBeFocused();

    await page.keyboard.press("Tab");
    await expect(dialog.getByRole("button", { name: "Keep files" })).toBeFocused();
    await page.keyboard.press("Shift+Tab");
    await expect(dialog.getByRole("button", { name: "Close overlay" })).toBeFocused();

    await page.keyboard.press("Escape");
    await expect(dialog).toBeHidden();
    await expect(chip).toBeFocused();
    await expect(modals).toContainText(
      "Select an overlay preview above to mount it in this stage.",
    );
  });

  test("sheets, alert dialog, and menu previews mount one at a time", async ({ page }) => {
    await openGallery(page);
    const modals = page.locator('[data-gallery-component="modals"]');
    const status = page.locator('[data-gallery-section="overlays"] > .gallery-status');

    await modals.getByRole("button", { name: "Bottom sheet", exact: true }).click();
    await expect(page.getByRole("dialog", { name: "File priorities" })).toBeVisible();
    await page.keyboard.press("Escape");
    await expect(page.getByRole("dialog", { name: "File priorities" })).toBeHidden();

    await modals.getByRole("button", { name: "Side sheet (start)", exact: true }).click();
    const sideSheet = page.getByRole("dialog", { name: "Folder details" });
    await expect(sideSheet).toBeVisible();
    await page.keyboard.press("Escape");
    await expect(sideSheet).toBeHidden();

    await modals.getByRole("button", { name: "Alert dialog", exact: true }).click();
    const alert = page.getByRole("alertdialog", { name: "Download folder full" });
    await expect(alert).toBeVisible();
    await alert.getByRole("button", { name: "Choose another folder" }).click();
    await expect(alert).toBeHidden();
    await expect(status).toHaveText("Overlay action: Choose another folder");

    await modals.getByRole("button", { name: "Menu", exact: true }).click();
    const menu = page.getByRole("menu", { name: "Queue actions" });
    await expect(menu).toBeVisible();
    await expect(menu.getByRole("menuitemcheckbox", { name: "Start when added" })).toBeFocused();
    await page.keyboard.press("End");
    await expect(menu.getByRole("menuitem", { name: "Remove completed" })).toBeFocused();
    await page.keyboard.press("Enter");
    await expect(menu).toBeHidden();
    await expect(status).toHaveText("Overlay action: Remove completed");
  });

  test("search view filters results and opens a selection", async ({ page }) => {
    await openGallery(page);
    const modals = page.locator('[data-gallery-component="modals"]');
    const status = page.locator('[data-gallery-section="overlays"] > .gallery-status');

    await modals.getByRole("button", { name: "Search results", exact: true }).click();
    const view = page.getByRole("dialog", { name: "Search torrents and open movies" });
    await expect(view).toBeVisible();
    const input = view.getByRole("searchbox");
    await expect(input).toHaveValue("blender");
    await expect(view.locator("[data-result]")).toHaveCount(3);
    await expect(view).not.toContainText("ubuntu-24.04.1-desktop-amd64.iso");

    await input.fill("no-such-torrent");
    await expect(view).toContainText("No torrents or movies match this search.");
    await input.fill("sintel");
    await expect(view.locator("[data-result]")).toHaveCount(1);
    await view.getByRole("button", { name: /Sintel \(2010\) 1080p/ }).click();
    await expect(view).toBeHidden();
    await expect(status).toHaveText("Opened search result: Sintel (2010) 1080p");
  });

  test("snackbars and tooltips react to user input", async ({ page }) => {
    await openGallery(page);
    const snackbars = page.locator('[data-gallery-component="snackbars"]');
    await snackbars.getByRole("button", { name: "Show snackbar" }).click();
    await expect(snackbars.getByRole("status")).toContainText(
      "ubuntu-24.04.1-desktop-amd64.iso added to the queue.",
    );
    await snackbars.getByRole("button", { name: "Dismiss notification" }).click();
    await expect(snackbars.getByRole("status")).toHaveCount(0);

    await snackbars.getByRole("button", { name: "Show error snackbar" }).click();
    await expect(snackbars.getByRole("alert")).toContainText("Download folder full.");
    await snackbars.getByRole("button", { name: "Dismiss error" }).click();
    await expect(snackbars.getByRole("alert")).toHaveCount(0);

    const tooltips = page.locator('[data-gallery-component="tooltips"]');
    const topTrigger = tooltips.getByRole("button", { name: "Pause downloads" });
    const topTooltip = tooltips.locator('[role="tooltip"]').first();
    await expect(topTooltip).toHaveAttribute("data-open", "false");
    await topTrigger.focus();
    await expect(topTooltip).toHaveAttribute("data-open", "true");
    await expect(topTooltip).toHaveText("Pause all active downloads");
    await expect(topTrigger).toHaveAccessibleDescription("Pause all active downloads");
    await page.keyboard.press("Escape");
    await expect(topTooltip).toHaveAttribute("data-open", "false");
  });

  test("carousel, navigation, and list specimens update shared status", async ({ page }) => {
    await openGallery(page);
    const layoutStatus = page.locator('[data-gallery-section="layout"] > .gallery-status');
    const carousel = page.locator('[data-gallery-component="carousel"]');

    await expect(carousel).toContainText("1 / 4");
    await carousel.getByRole("button", { name: "Next movie" }).click();
    await expect(carousel).toContainText("2 / 4");
    await carousel.locator("li:not([inert])").getByRole("button", { name: "Details" }).click();
    await expect(layoutStatus).toHaveText("Selected open movie: Sintel");

    await carousel.getByRole("button", { name: "Next movie" }).focus();
    await page.keyboard.press("End");
    await expect(carousel).toContainText("4 / 4");
    await page.keyboard.press("ArrowRight");
    await expect(carousel).toContainText("1 / 4");

    const navigation = page.locator('[data-gallery-component="navigation"]');
    const compactNav = navigation.locator('.gallery-nav-stage[data-size="compact"]');
    await compactNav.getByRole("button", { name: "Search" }).click();
    await expect(layoutStatus).toHaveText("Navigation changed to Search");
    for (const stage of await navigation.locator(".gallery-nav-stage").all()) {
      await expect(stage.getByRole("button", { name: "Search" })).toHaveAttribute(
        "aria-current",
        "page",
      );
    }

    const list = page.locator('[data-gallery-component="lists"]');
    await list.getByRole("button", { name: /ubuntu-24\.04\.1-desktop-amd64\.iso/ }).click();
    await expect(layoutStatus).toHaveText("Opened ubuntu-24.04.1-desktop-amd64.iso");
  });

  test("data table virtualizes, sorts, and activates rows", async ({ page }) => {
    await openGallery(page, { theme: "light", density: "comfortable", dir: "ltr" });
    const panel = page.locator('[data-gallery-component="data-table"]');
    const grid = panel.getByRole("grid", { name: "Sample Linux ISO catalogue" });
    await expect(grid).toHaveAttribute("aria-rowcount", "1001");
    await expect(grid).toHaveAttribute("aria-colcount", "4");
    const renderedRows = grid.locator('[role="row"]');
    expect(await renderedRows.count()).toBeLessThan(40);

    const sortStatus = panel.locator("[data-gallery-sort-status]");
    await expect(sortStatus).toContainText("Sorted by Distribution, ascending");
    const sizeHeader = grid.locator('[role="columnheader"][data-column-id="size"]');
    await sizeHeader.click();
    await expect(sortStatus).toContainText("Sorted by Size, ascending");
    await expect(sizeHeader).toHaveAttribute("aria-sort", "ascending");
    await sizeHeader.click();
    await expect(sortStatus).toContainText("Sorted by Size, descending");
    await expect(sizeHeader).toHaveAttribute("aria-sort", "descending");

    const firstRow = grid.locator('[role="row"][aria-rowindex="2"]');
    const firstCell = firstRow.locator('[role="gridcell"]').first();
    await firstCell.focus();
    await firstCell.press("ArrowDown");
    await expect(
      grid.locator('[role="row"][aria-rowindex="3"] [role="gridcell"]').first(),
    ).toBeFocused();
    await page.keyboard.press("Enter");
    await expect(panel.getByRole("status")).toContainText("Activated row: ");
    await expect(panel.getByRole("status")).toContainText(".iso");

    const empty = panel.getByRole("grid", { name: "Empty Linux ISO catalogue" });
    await expect(empty).toHaveAttribute("aria-rowcount", "2");
    await expect(empty).toContainText("No Linux ISO entries match the current filters.");
  });
});
