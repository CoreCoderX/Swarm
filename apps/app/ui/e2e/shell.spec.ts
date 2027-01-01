import AxeBuilder from "@axe-core/playwright";
import { expect, test, type Page } from "@playwright/test";

async function openHome(page: Page, width = 1280, height = 900): Promise<void> {
  await page.setViewportSize({ width, height });
  await page.emulateMedia({ reducedMotion: "reduce" });
  await page.goto("/");
  await page.locator("[data-shell]").waitFor();
  await page.evaluate(async () => {
    await document.fonts.ready;
  });
}

test.describe("adaptive app shell", () => {
  test("switches navigation between bar, rail, and drawer with the window size class", async ({
    page,
  }) => {
    await openHome(page, 480, 800);
    const shell = page.locator("[data-shell]");
    const nav = page.getByRole("navigation", { name: "Primary navigation" });

    await expect(shell).toHaveAttribute("data-size", "compact");
    await expect(nav).toBeVisible();
    await expect(nav).toHaveClass(/\bnav-bar\b/);
    await expect(nav.getByRole("button", { name: "Torrents" })).toHaveAttribute(
      "aria-current",
      "page",
    );
    await expect(page.getByRole("heading", { level: 1, name: "Torrents" })).toBeVisible();

    await page.setViewportSize({ width: 700, height: 800 });
    await expect(shell).toHaveAttribute("data-size", "medium");
    await expect(nav).toHaveClass(/\bnav-rail\b/);

    await page.setViewportSize({ width: 1280, height: 900 });
    await expect(shell).toHaveAttribute("data-size", "expanded");
    await expect(nav).toHaveClass(/\bnav-drawer\b/);

    await nav.getByRole("button", { name: "Settings" }).click();
    await expect(page).toHaveURL(/\/settings$/);
    await expect(page.getByRole("heading", { level: 1, name: "Settings" })).toBeVisible();
    await expect(nav.getByRole("button", { name: "Settings" })).toHaveAttribute(
      "aria-current",
      "page",
    );

    await nav.getByRole("button", { name: "Diagnostics" }).click();
    await expect(page).toHaveURL(/\/diagnostics$/);
    await expect(page.getByRole("heading", { level: 1, name: "Diagnostics" })).toBeVisible();
    await expect(nav.getByRole("button", { name: "Diagnostics" })).toHaveAttribute(
      "aria-current",
      "page",
    );

    await nav.getByRole("button", { name: "Torrents" }).click();
    await expect(page).toHaveURL(/\/$/);
    await expect(nav.getByRole("button", { name: "Torrents" })).toHaveAttribute(
      "aria-current",
      "page",
    );
  });

  test("compacts torrents to bottom sheets, fitting columns, and an overflow action menu", async ({
    page,
  }) => {
    await openHome(page, 480, 800);
    const grid = page.getByRole("grid", { name: "Torrent queue" });
    const toolbar = page.getByRole("toolbar", { name: "Torrent actions" });
    await expect(page.getByText("No torrents yet.")).toBeVisible();

    // Dialogs open as thumb-reachable bottom sheets on compact windows.
    await page.getByRole("button", { name: "Add torrent" }).click();
    const addDialog = page.getByRole("dialog", { name: "Add torrent" });
    await expect(addDialog).toHaveClass(/\bsheet\b/);
    await addDialog.getByRole("tab", { name: "Magnet" }).click();
    await addDialog
      .getByLabel("Magnet link")
      .fill(
        `magnet:?xt=urn:btih:${"a".repeat(40)}&dn=Compact%20Movie&tr=udp%3A%2F%2Ftracker.example.org%3A6969%2Fannounce`,
      );
    await addDialog.getByRole("button", { name: "Preview" }).click();
    await expect(addDialog.locator("[data-preview-name]")).toHaveText("Compact Movie");
    await addDialog.getByRole("button", { name: "Add torrent", exact: true }).click();
    await expect(addDialog).toBeHidden();
    await expect(grid.getByRole("gridcell", { name: "Compact Movie", exact: true })).toBeVisible();
    await expect(page.locator("[data-selection-label]")).toHaveText(
      "Selected torrent: Compact Movie",
    );

    // Only the compact columns stay in the table; secondary actions move into
    // the overflow menu with the same enablement rules.
    await expect(grid.getByRole("columnheader")).toHaveText(["Name", "Status", "Progress"]);
    await expect(toolbar.getByRole("button", { name: "Pause", exact: true })).toBeVisible();
    await expect(toolbar.getByRole("button", { name: "Resume", exact: true })).toBeVisible();
    await expect(toolbar.getByRole("button", { name: "Details", exact: true })).toBeVisible();
    await expect(toolbar.getByRole("button", { name: "Force recheck", exact: true })).toHaveCount(
      0,
    );
    await expect(toolbar.getByRole("button", { name: "Remove", exact: true })).toHaveCount(0);

    const more = toolbar.getByRole("button", { name: "More actions" });
    await expect(more).toHaveAttribute("aria-haspopup", "menu");
    await more.click();
    const menu = page.getByRole("menu", { name: "More torrent actions" });
    await expect(menu).toBeVisible();
    await expect(menu.getByRole("menuitem")).toHaveText([
      "Force start",
      "Force recheck",
      "Labels",
      "Move up",
      "Move down",
      "Remove",
    ]);
    await expect(menu.getByRole("menuitem", { name: "Move up", exact: true })).toBeDisabled();
    await menu.getByRole("menuitem", { name: "Remove", exact: true }).click();

    // Confirmation dialogs from the overflow menu are bottom sheets too.
    const removeDialog = page.getByRole("alertdialog", { name: "Remove torrent?" });
    await expect(removeDialog).toHaveClass(/\bsheet\b/);
    await expect(removeDialog.getByRole("button", { name: "Remove, keep files" })).toBeVisible();
    await removeDialog.locator("footer").getByRole("button", { name: "Cancel" }).click();
    await expect(removeDialog).toBeHidden();

    // Widening the window restores the full toolbar and all nine columns.
    await page.setViewportSize({ width: 1280, height: 900 });
    await expect(grid.getByRole("columnheader")).toHaveCount(9);
    await expect(toolbar.getByRole("button", { name: "Force recheck", exact: true })).toBeVisible();
    await expect(toolbar.getByRole("button", { name: "More actions" })).toHaveCount(0);
  });

  test("diagnostics runs the mock IPC round-trip and surfaces typed errors", async ({ page }) => {
    await openHome(page);
    const nav = page.getByRole("navigation", { name: "Primary navigation" });
    await nav.getByRole("button", { name: "Diagnostics" }).click();
    await expect(page).toHaveURL(/\/diagnostics$/);

    await expect(page.locator("[data-projection-status]")).toHaveText("Current");
    await expect(page.locator("[data-projection-label]")).toHaveText("swarm");
    await expect(page.locator("[data-projection-counter]")).toHaveText("7");
    await expect(page.locator("[data-projection-last-seq]")).toHaveText("2");
    await expect(page.locator("[data-last-run-attempts]")).toHaveText("1");
    await expect(page.locator("[data-last-run-events]")).toHaveText("2");
    await expect(page.locator("[data-last-run-rejection]")).toHaveText("None");
    await expect(page.locator("[data-last-run-response]")).toHaveText(
      "counter 7, snapshot #1, delta #2",
    );

    const label = page.getByRole("textbox", { name: "Label" });
    const increment = page.getByRole("slider", { name: "Increment" });
    await label.fill("alpha");
    await increment.focus();
    await increment.press("Home");
    await increment.press("ArrowRight");
    await increment.press("ArrowRight");
    await expect(increment).toHaveValue("3");
    await page.getByRole("button", { name: "Run round-trip" }).click();
    await expect(page.locator("[data-projection-label]")).toHaveText("alpha");
    await expect(page.locator("[data-projection-counter]")).toHaveText("3");
    await expect(page.locator("[data-projection-status]")).toHaveText("Current");
    await expect(page.locator("[data-last-run-response]")).toHaveText(
      "counter 3, snapshot #1, delta #2",
    );

    const testError = page.getByRole("button", { name: "Test error envelope" });
    await testError.click();
    const alert = page.getByRole("alert");
    await expect(alert).toHaveCount(1);
    await expect(alert).toContainText("The request was not valid.");
    await expect(page.locator("[data-projection-status]")).toHaveText("Stale");
    await expect(page.locator("[data-projection-label]")).toHaveText("alpha");
    await expect(page.locator("[data-projection-counter]")).toHaveText("3");
    await expect(page.locator("[data-projection-error]")).toContainText(
      "invalid_request: The request was not valid.",
    );
    await expect(page.locator("[data-last-run-response]")).toHaveCount(0);

    // A repeated failure with the same code merges into one toast.
    await testError.click();
    await expect(page.getByRole("alert")).toHaveCount(1);

    await label.fill("swarm");
    await increment.focus();
    await increment.press("Home");
    await page.getByRole("button", { name: "Run round-trip" }).click();
    await expect(page.locator("[data-projection-status]")).toHaveText("Current");
    await expect(page.locator("[data-projection-counter]")).toHaveText("1");
    await expect(page.locator("[data-last-run-response]")).toHaveText(
      "counter 1, snapshot #1, delta #2",
    );
    await expect(page.locator("[data-projection-error]")).toHaveCount(0);
    await expect(page.getByRole("alert")).toHaveCount(0);

    await testError.click();
    await expect(page.getByRole("alert")).toContainText("The request was not valid.");
    await page.getByRole("button", { name: "Dismiss error" }).click();
    await expect(page.getByRole("alert")).toHaveCount(0);
  });

  test("appearance sheet persists theme, density, and direction across reloads", async ({
    page,
  }) => {
    await openHome(page);
    const root = page.locator("html");

    await page.getByRole("button", { name: "Appearance" }).click();
    let sheet = page.getByRole("dialog", { name: "Appearance" });
    await expect(sheet).toBeVisible();
    await sheet.getByRole("radio", { name: "Dark" }).check();
    await sheet.getByRole("radio", { name: "Compact" }).check();
    await sheet.getByRole("radio", { name: "Right to left" }).check();
    await expect(root).toHaveAttribute("data-theme", "dark");
    await expect(root).toHaveAttribute("data-density", "compact");
    await expect(root).toHaveAttribute("dir", "rtl");
    await sheet.getByRole("button", { name: "Done" }).click();
    await expect(sheet).toBeHidden();

    await page.reload();
    await page.locator("[data-shell]").waitFor();
    await expect(root).toHaveAttribute("data-theme", "dark");
    await expect(root).toHaveAttribute("data-density", "compact");
    await expect(root).toHaveAttribute("dir", "rtl");

    await page.getByRole("button", { name: "Appearance" }).click();
    sheet = page.getByRole("dialog", { name: "Appearance" });
    await sheet.getByRole("button", { name: "Reset to defaults" }).click();
    await expect(root).toHaveAttribute("data-theme", "light");
    await expect(root).toHaveAttribute("data-density", "comfortable");
    await expect(root).toHaveAttribute("dir", "ltr");
    await page.keyboard.press("Escape");
    await expect(sheet).toBeHidden();

    await page.reload();
    await page.locator("[data-shell]").waitFor();
    await expect(root).toHaveAttribute("data-theme", "light");
    await expect(root).toHaveAttribute("data-density", "comfortable");
    await expect(root).toHaveAttribute("dir", "ltr");
  });

  test("gallery opens from the shell with its appearance and links back", async ({ page }) => {
    await openHome(page);
    await page.getByRole("button", { name: "Appearance" }).click();
    const sheet = page.getByRole("dialog", { name: "Appearance" });
    await sheet.getByRole("radio", { name: "AMOLED" }).check();
    await sheet.getByRole("button", { name: "Done" }).click();

    const nav = page.getByRole("navigation", { name: "Primary navigation" });
    await nav.getByRole("button", { name: "Gallery" }).click();
    await expect(page).toHaveURL(/\/gallery$/);
    await expect(page.locator("[data-gallery-root]")).toBeVisible();
    await expect(page.locator("html")).toHaveAttribute("data-theme", "amoled");

    await page.getByRole("link", { name: "Back to app" }).click();
    await expect(page).toHaveURL(/\/$/);
    await expect(page.locator("[data-shell]")).toBeVisible();
    await expect(page.locator("html")).toHaveAttribute("data-theme", "amoled");
  });
});

test.describe("app shell accessibility", () => {
  test("axe: torrents shell in light comfortable ltr", async ({ page }) => {
    await openHome(page);
    const results = await new AxeBuilder({ page }).analyze();
    expect(results.violations).toEqual([]);
  });

  test("axe: settings screen in light comfortable ltr", async ({ page }) => {
    await openHome(page);
    await page.goto("/settings");
    await expect(page.locator("[data-settings]")).toBeVisible();
    await expect(page.locator("[data-testid='settings-loading']")).toHaveCount(0);
    const results = await new AxeBuilder({ page }).analyze();
    expect(results.violations).toEqual([]);
  });

  test("axe: diagnostics with an error toast", async ({ page }) => {
    await openHome(page);
    await page.goto("/diagnostics");
    await expect(page.locator("[data-projection-status]")).toHaveText("Current");
    await page.getByRole("button", { name: "Test error envelope" }).click();
    await expect(page.getByRole("alert")).toBeVisible();
    const results = await new AxeBuilder({ page }).analyze();
    expect(results.violations).toEqual([]);
  });

  test("axe: appearance sheet in dark compact rtl", async ({ page }) => {
    await openHome(page);
    await page.getByRole("button", { name: "Appearance" }).click();
    const sheet = page.getByRole("dialog", { name: "Appearance" });
    await sheet.getByRole("radio", { name: "Dark" }).check();
    await sheet.getByRole("radio", { name: "Compact" }).check();
    await sheet.getByRole("radio", { name: "Right to left" }).check();
    const results = await new AxeBuilder({ page }).analyze();
    expect(results.violations).toEqual([]);
  });
});
