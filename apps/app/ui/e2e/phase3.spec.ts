import AxeBuilder from "@axe-core/playwright";
import { expect, test, type Locator, type Page } from "@playwright/test";

const HASH_ALPHA = "a".repeat(40);
const HASH_BETA = "b".repeat(40);
const HASH_GAMMA = "c".repeat(40);
const HASH_DETAILS = "d".repeat(40);
const HASH_DELETE_LABEL = "e".repeat(40);
const HASH_DROPPED_MAGNET = "1".repeat(40);
const HASH_DROPPED_FILE = "2".repeat(40);
const HASH_PASTED = "3".repeat(40);
const HASH_COLLECTION = "4".repeat(40);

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

function toolbarButton(page: Page, name: string): Locator {
  return toolbar(page).getByRole("button", { name, exact: true });
}

function magnetFor(hash: string, name: string, trackers: readonly string[] = []): string {
  const params = [`xt=urn:btih:${hash}`, `dn=${encodeURIComponent(name)}`];
  for (const tracker of trackers) {
    params.push(`tr=${encodeURIComponent(tracker)}`);
  }
  return `magnet:?${params.join("&")}`;
}

function addDialog(page: Page): Locator {
  return page.getByRole("dialog", { name: "Add torrent" });
}

function detailsSheet(page: Page): Locator {
  return page.getByRole("dialog", { name: "Torrent details" });
}

async function selectTorrent(page: Page, name: string): Promise<void> {
  await queue(page).getByRole("gridcell", { name, exact: true }).click();
  await expect(page.locator("[data-selection-label]")).toHaveText(`Selected torrent: ${name}`);
}

async function openDetails(page: Page): Promise<void> {
  await toolbarButton(page, "Details").click();
  await expect(detailsSheet(page).locator("[data-details-sheet]")).toBeVisible();
  await expect(detailsSheet(page).locator("[data-details-loading]")).toHaveCount(0);
}

async function addMagnet(
  page: Page,
  hash: string,
  name: string,
  trackers: readonly string[] = [],
): Promise<void> {
  await page.getByRole("button", { name: "Add torrent" }).click();
  const dialog = addDialog(page);
  await dialog.getByRole("tab", { name: "Magnet" }).click();
  await dialog.getByLabel("Magnet link").fill(magnetFor(hash, name, trackers));
  await dialog.getByRole("button", { name: "Preview" }).click();
  await expect(dialog.locator("[data-preview-name]")).toHaveText(name);
  await dialog.getByRole("button", { name: "Add torrent", exact: true }).click();
  await expect(dialog).toBeHidden();
  await expect(queue(page).getByRole("gridcell", { name, exact: true })).toBeVisible();
}

function mockTorrentMarker(options: {
  hash: string;
  name: string;
  files: readonly { path: string; length: number }[];
  trackers?: readonly string[];
}): Buffer {
  const payload = {
    mock: "swarm-created-torrent",
    infoHash: options.hash,
    name: options.name,
    totalBytes: options.files.reduce((sum, file) => sum + file.length, 0),
    trackers: options.trackers ?? ["udp://tracker.example.org:6969/announce"],
    files: options.files,
  };
  return Buffer.from(JSON.stringify(payload), "utf8");
}

async function settingsSection(page: Page, id: string): Promise<Locator> {
  const section = page.getByTestId(`settings-section-${id}`);
  await expect(section).toBeVisible();
  return section;
}

test.describe("phase 3 torrent management", () => {
  test("adds torrents from magnet, URL, file, drag-drop, and clipboard with preview, selection, and save path", async ({
    page,
  }) => {
    await openApp(page);
    const grid = queue(page);
    await expect(page.getByText("No torrents yet.")).toBeVisible();

    // Magnet with preview, trackers, and inline empty-file validation first.
    await page.getByRole("button", { name: "Add torrent" }).click();
    let dialog = addDialog(page);
    await dialog.getByRole("button", { name: "Preview" }).click();
    await expect(dialog.locator("[data-file-error]")).toHaveText("This field is required.");
    await dialog.getByRole("tab", { name: "Magnet" }).click();
    await dialog
      .getByLabel("Magnet link")
      .fill(
        magnetFor(HASH_ALPHA, "Ubuntu 24.04.2 Desktop", [
          "udp://tracker.example.org:6969/announce",
        ]),
      );
    await dialog.getByRole("button", { name: "Preview" }).click();
    await expect(dialog.locator("[data-preview-name]")).toHaveText("Ubuntu 24.04.2 Desktop");
    await expect(dialog.locator("[data-preview-hash]")).toHaveText(HASH_ALPHA);
    await expect(dialog.locator("[data-preview-size]")).toHaveText("128 MiB");
    await expect(dialog.locator("[data-preview-trackers]")).toContainText(
      "udp://tracker.example.org:6969/announce",
    );
    await expect(dialog.getByRole("checkbox", { name: "Ubuntu 24.04.2 Desktop" })).toBeChecked();
    await expect(dialog.locator("[data-file-list]")).toContainText("128 MiB");
    await expect(dialog.locator("[data-selection-summary]")).toContainText("1 of 1 files selected");
    await dialog.getByRole("button", { name: "Add torrent", exact: true }).click();
    await expect(dialog).toBeHidden();
    await expect(grid.getByRole("gridcell", { name: "Ubuntu 24.04.2 Desktop" })).toBeVisible();
    await expect(page.locator("[data-torrent-status]")).toHaveText("Added Ubuntu 24.04.2 Desktop.");
    await expect(page.locator("[data-selection-label]")).toHaveText(
      "Selected torrent: Ubuntu 24.04.2 Desktop",
    );

    // URL with a custom save path and force start.
    await page.getByRole("button", { name: "Add torrent" }).click();
    dialog = addDialog(page);
    await dialog.getByRole("tab", { name: "URL" }).click();
    await dialog
      .getByLabel("Torrent URL")
      .fill("https://mirror.example.org/releases/Debian%2012.7.0.torrent");
    await dialog.getByLabel("Save to").fill("/home/demo/ISOs");
    await dialog.getByRole("checkbox", { name: "Force start" }).check();
    await dialog.getByRole("button", { name: "Preview" }).click();
    await expect(dialog.locator("[data-preview-name]")).toHaveText("Debian 12.7.0");
    await dialog.getByRole("button", { name: "Add torrent", exact: true }).click();
    await expect(dialog).toBeHidden();
    await expect(page.locator("[data-selection-label]")).toHaveText(
      "Selected torrent: Debian 12.7.0",
    );
    await expect(toolbarButton(page, "Force start")).toBeDisabled();
    await openDetails(page);
    let sheet = detailsSheet(page);
    await expect(sheet.locator("[data-detail-hash]")).toHaveText(/^[0-9a-f]{40}$/u);
    await expect(sheet.locator("[data-detail-state]")).toHaveText("Downloading");
    await expect(sheet.getByText("/home/demo/ISOs")).toBeVisible();
    await sheet.getByRole("button", { name: "Close torrent details" }).click();
    await expect(sheet).toBeHidden();

    // File upload with a multi-file preview, deselected file, and save path.
    await page.getByRole("button", { name: "Add torrent" }).click();
    dialog = addDialog(page);
    await dialog.locator('input[type="file"]').setInputFiles({
      name: "collection.torrent",
      mimeType: "application/x-bittorrent",
      buffer: mockTorrentMarker({
        hash: HASH_COLLECTION,
        name: "Collection",
        files: [
          { path: "Collection/a.bin", length: 1024 },
          { path: "Collection/b.bin", length: 2048 },
          { path: "Collection/c.bin", length: 4096 },
        ],
      }),
    });
    await expect(dialog.locator("[data-selected-file]")).toContainText("collection.torrent (");
    await dialog.getByLabel("Save to").fill("/home/demo/Collection");
    await dialog.getByRole("button", { name: "Preview" }).click();
    await expect(dialog.locator("[data-preview-name]")).toHaveText("Collection");
    await expect(dialog.locator("[data-preview-size]")).toHaveText("7 KiB");
    await expect(dialog.locator("[data-file-list]")).toContainText("Collection/c.bin");
    await dialog.getByLabel("Priority for Collection/c.bin").selectOption("high");
    await dialog.getByRole("checkbox", { name: "Collection/b.bin" }).uncheck();
    await expect(dialog.locator("[data-selection-summary]")).toContainText("2 of 3 files selected");
    await expect(dialog.locator("[data-selection-summary]")).toContainText("5 KiB");
    await dialog.getByRole("button", { name: "Add torrent", exact: true }).click();
    await expect(dialog).toBeHidden();
    await expect(page.locator("[data-selection-label]")).toHaveText("Selected torrent: Collection");
    await openDetails(page);
    sheet = detailsSheet(page);
    await expect(sheet.locator("[data-detail-hash]")).toHaveText(HASH_COLLECTION);
    await expect(sheet.getByText("/home/demo/Collection")).toBeVisible();
    await sheet.getByRole("tab", { name: "Files" }).click();
    await expect(sheet.locator("[data-files-summary]")).toContainText("2 of 3 selected");
    await expect(sheet.getByRole("checkbox", { name: "Collection/a.bin" })).toBeChecked();
    await expect(sheet.getByRole("checkbox", { name: "Collection/b.bin" })).not.toBeChecked();
    await expect(sheet.getByRole("checkbox", { name: "Collection/c.bin" })).toBeChecked();
    await expect(sheet.getByLabel("Priority for Collection/a.bin")).toHaveValue("normal");
    await expect(sheet.getByLabel("Priority for Collection/b.bin")).toHaveValue("skip");
    await expect(sheet.getByLabel("Priority for Collection/c.bin")).toHaveValue("high");
    await sheet.getByLabel("Priority for Collection/a.bin").selectOption("low");
    await sheet.getByRole("button", { name: "Apply selection" }).click();
    await expect(sheet.locator("[data-files-message]")).toHaveText("File selection saved.");
    await expect(sheet.getByLabel("Priority for Collection/a.bin")).toHaveValue("low");
    await sheet.getByRole("button", { name: "Close torrent details" }).click();
    await expect(sheet).toBeHidden();

    // Drag a magnet link onto the list.
    const draggedText = magnetFor(HASH_DROPPED_MAGNET, "Dropped Magnet");
    const textDrag = await page.evaluateHandle((text) => {
      const data = new DataTransfer();
      data.setData("text/uri-list", text);
      return data;
    }, draggedText);
    await page.dispatchEvent("body", "dragenter", { dataTransfer: textDrag });
    await expect(page.locator("[data-drop-overlay]")).toContainText("Release to add");
    await page.dispatchEvent("body", "drop", { dataTransfer: textDrag });
    await expect(page.locator("[data-drop-overlay]")).toHaveCount(0);
    dialog = addDialog(page);
    await expect(dialog.getByLabel("Magnet link")).toHaveValue(draggedText);
    await dialog.getByRole("button", { name: "Preview" }).click();
    await expect(dialog.locator("[data-preview-name]")).toHaveText("Dropped Magnet");
    await dialog.getByRole("button", { name: "Add torrent", exact: true }).click();
    await expect(dialog).toBeHidden();
    await expect(grid.getByRole("gridcell", { name: "Dropped Magnet" })).toBeVisible();

    // Drag a .torrent file onto the list.
    const droppedFileMarker = mockTorrentMarker({
      hash: HASH_DROPPED_FILE,
      name: "Dropped File",
      files: [{ path: "dropped.bin", length: 2048 }],
    });
    const fileDrag = await page.evaluateHandle((content) => {
      const data = new DataTransfer();
      data.items.add(new File([content], "dropped.torrent", { type: "application/x-bittorrent" }));
      return data;
    }, droppedFileMarker.toString("utf8"));
    await page.dispatchEvent("body", "dragenter", { dataTransfer: fileDrag });
    await expect(page.locator("[data-drop-overlay]")).toBeVisible();
    await page.dispatchEvent("body", "drop", { dataTransfer: fileDrag });
    dialog = addDialog(page);
    await expect(dialog.locator("[data-selected-file]")).toContainText("dropped.torrent (");
    await dialog.getByRole("button", { name: "Preview" }).click();
    await expect(dialog.locator("[data-preview-name]")).toHaveText("Dropped File");
    await dialog.getByRole("button", { name: "Add torrent", exact: true }).click();
    await expect(dialog).toBeHidden();
    await expect(grid.getByRole("gridcell", { name: "Dropped File" })).toBeVisible();

    // Paste a magnet link while the Torrents screen has focus.
    const pasted = magnetFor(HASH_PASTED, "Pasted Magnet");
    await page.evaluate((text) => {
      const data = new DataTransfer();
      data.setData("text/plain", text);
      window.dispatchEvent(
        new ClipboardEvent("paste", { clipboardData: data, bubbles: true, cancelable: true }),
      );
    }, pasted);
    dialog = addDialog(page);
    await expect(dialog.getByLabel("Magnet link")).toHaveValue(pasted);
    await dialog.getByRole("button", { name: "Preview" }).click();
    await expect(dialog.locator("[data-preview-name]")).toHaveText("Pasted Magnet");
    await dialog.getByRole("button", { name: "Add torrent", exact: true }).click();
    await expect(dialog).toBeHidden();
    await expect(grid.getByRole("gridcell", { name: "Pasted Magnet" })).toBeVisible();

    await expect(grid).toHaveAttribute("aria-rowcount", "7");
    await expect(page.locator("[data-stat=total]")).toHaveText("6");
  });

  test("pauses, resumes, force-starts, rechecks, reorders the queue, filters, labels, and removes with or without files", async ({
    page,
  }) => {
    await openApp(page);
    await addMagnet(page, HASH_ALPHA, "Alpha");
    await addMagnet(page, HASH_BETA, "Beta");
    await addMagnet(page, HASH_GAMMA, "Gamma");
    const grid = queue(page);

    // Pause and resume.
    await selectTorrent(page, "Alpha");
    await toolbarButton(page, "Pause").click();
    await expect(page.locator("[data-torrent-status]")).toHaveText("Paused Alpha.");
    const alphaRow = grid
      .getByRole("row")
      .filter({ has: page.getByRole("gridcell", { name: "Alpha", exact: true }) });
    await expect(alphaRow.getByRole("gridcell", { name: "Paused", exact: true })).toBeVisible();
    await expect(toolbarButton(page, "Pause")).toBeDisabled();
    await toolbarButton(page, "Resume").click();
    await expect(page.locator("[data-torrent-status]")).toHaveText("Resumed Alpha.");
    await expect(
      alphaRow.getByRole("gridcell", { name: "Downloading", exact: true }),
    ).toBeVisible();
    await expect.poll(async () => page.locator("[data-stat=paused]").textContent()).toBe("0");

    // Force start disables the action.
    await toolbarButton(page, "Force start").click();
    await expect(page.locator("[data-torrent-status]")).toHaveText("Force-started Alpha.");
    await expect(toolbarButton(page, "Force start")).toBeDisabled();

    // Recheck moves the row to Checking and returns to Downloading after a tick.
    await toolbarButton(page, "Force recheck").click();
    await expect(page.locator("[data-torrent-status]")).toHaveText("Rechecking Alpha.");
    await expect(alphaRow.getByRole("gridcell", { name: "Checking", exact: true })).toBeVisible();
    await expect(alphaRow.getByRole("gridcell", { name: "Downloading", exact: true })).toBeVisible({
      timeout: 5_000,
    });

    // Queue reordering.
    const rowNames = async (): Promise<(string | null)[]> =>
      grid.locator(".data-table__row .data-table__cell[data-cell-col='0']").allTextContents();
    expect(await rowNames()).toEqual(["Alpha", "Beta", "Gamma"]);
    await selectTorrent(page, "Gamma");
    await toolbarButton(page, "Move up").click();
    await expect(page.locator("[data-torrent-status]")).toHaveText("Queue order updated.");
    await expect.poll(rowNames).toEqual(["Alpha", "Gamma", "Beta"]);
    await toolbarButton(page, "Move down").click();
    await expect.poll(rowNames).toEqual(["Alpha", "Beta", "Gamma"]);

    // Labels dialog validation and application.
    await selectTorrent(page, "Beta");
    await toolbarButton(page, "Labels").click();
    const labelDialog = page.getByRole("dialog", { name: "Labels" });
    await labelDialog.getByLabel("Labels").fill("x".repeat(65));
    await labelDialog.getByRole("button", { name: "Apply labels" }).click();
    await expect(labelDialog.locator("[data-labels-error]")).toHaveText("Value is too long.");
    await labelDialog.getByLabel("Labels").fill("linux, ISO, iso");
    await labelDialog.getByRole("button", { name: "Apply labels" }).click();
    await expect(labelDialog).toBeHidden();
    await expect(page.locator("[data-torrent-status]")).toHaveText("Labels updated for Beta.");
    const betaRow = grid
      .getByRole("row")
      .filter({ has: page.getByRole("gridcell", { name: "Beta", exact: true }) });
    await expect(betaRow.getByRole("gridcell", { name: "ISO, linux", exact: true })).toBeVisible();

    // Label filters and search.
    const labelsGroup = page.getByRole("group", { name: "Labels" });
    await expect(labelsGroup.getByRole("button", { name: "Label: ISO" })).toBeVisible();
    await labelsGroup.getByRole("button", { name: "Label: linux" }).click();
    await expect(grid.getByRole("gridcell", { name: "Alpha", exact: true })).toHaveCount(0);
    await expect(grid.getByRole("gridcell", { name: "Beta", exact: true })).toBeVisible();
    await labelsGroup.getByRole("button", { name: "Label: linux" }).click();
    await expect(grid.getByRole("gridcell", { name: "Alpha", exact: true })).toBeVisible();

    const search = page.getByRole("searchbox", { name: "Search torrents" });
    await search.fill("Gamma");
    await expect(grid.getByRole("gridcell", { name: "Gamma", exact: true })).toBeVisible();
    await expect(grid.getByRole("gridcell", { name: "Alpha", exact: true })).toHaveCount(0);
    await page.getByRole("button", { name: "Clear search" }).click();
    await expect(grid.getByRole("gridcell", { name: "Alpha", exact: true })).toBeVisible();

    const filters = page.getByRole("group", { name: "Filter torrents" });
    await filters.getByRole("button", { name: "Paused" }).click();
    await expect(page.getByText("No torrents match the current search and filters.")).toBeVisible();
    await filters.getByRole("button", { name: "All" }).click();
    await expect(grid.getByRole("gridcell", { name: "Alpha", exact: true })).toBeVisible();

    // Remove without deleting files, cancel first, then remove and delete files.
    await selectTorrent(page, "Alpha");
    await toolbarButton(page, "Remove").click();
    let confirm = page.getByRole("alertdialog", { name: "Remove torrent?" });
    await expect(confirm).toContainText("Remove Alpha from the queue?");
    await confirm.locator("footer").getByRole("button", { name: "Cancel" }).click();
    await expect(confirm).toBeHidden();
    await expect(grid.getByRole("gridcell", { name: "Alpha", exact: true })).toBeVisible();

    await toolbarButton(page, "Remove").click();
    confirm = page.getByRole("alertdialog", { name: "Remove torrent?" });
    await confirm.getByRole("button", { name: "Remove, keep files" }).click();
    await expect(confirm).toBeHidden();
    await expect(page.locator("[data-torrent-status]")).toHaveText("Removed Alpha.");
    await expect(grid.getByRole("gridcell", { name: "Alpha", exact: true })).toHaveCount(0);
    await expect(grid).toHaveAttribute("aria-rowcount", "3");

    await selectTorrent(page, "Gamma");
    await toolbarButton(page, "Remove").click();
    confirm = page.getByRole("alertdialog", { name: "Remove torrent?" });
    await confirm.getByRole("button", { name: "Remove and delete files" }).click();
    await expect(confirm).toBeHidden();
    await expect(page.locator("[data-torrent-status]")).toHaveText("Removed Gamma.");
    await expect(grid.getByRole("gridcell", { name: "Gamma", exact: true })).toHaveCount(0);
    await expect(grid).toHaveAttribute("aria-rowcount", "2");
    await expect(grid.getByRole("gridcell", { name: "Beta", exact: true })).toBeVisible();
  });

  test("torrent details sheet edits labels, seed goal, files, trackers, pieces, and speed limits", async ({
    page,
  }) => {
    await openApp(page);
    await addMagnet(page, HASH_DETAILS, "Details Torrent", [
      "udp://tracker.example.org:6969/announce",
      "https://tracker.example.org/announce",
    ]);
    await selectTorrent(page, "Details Torrent");
    await openDetails(page);
    const sheet = detailsSheet(page);

    // General tab.
    await expect(sheet.locator("[data-detail-hash]")).toHaveText(HASH_DETAILS);
    await expect(sheet.locator("[data-detail-state]")).toHaveText("Downloading");
    await expect(sheet.locator("[data-detail-downloaded]")).toBeVisible();
    const labelsField = sheet.getByRole("textbox", { name: "Labels" });
    await labelsField.fill("movies, 1080p");
    await sheet.getByRole("button", { name: "Apply labels" }).click();
    await expect(sheet.locator("[data-labels-message]")).toHaveText("Labels saved.");
    await expect(labelsField).toHaveValue("1080p, movies");

    await sheet.getByLabel("Ratio goal").fill("0");
    await sheet.getByRole("button", { name: "Save goal" }).click();
    await expect(sheet.getByLabel("Ratio goal")).toHaveAttribute("aria-invalid", "true");
    await expect(sheet.getByText("Must be greater than zero.")).toBeVisible();
    await sheet.getByLabel("Ratio goal").fill("1.5");
    await sheet.getByLabel("Time goal (minutes)").fill("60");
    await sheet.getByRole("button", { name: "Save goal" }).click();
    await expect(sheet.locator("[data-seed-message]")).toHaveText("Seeding goal saved.");
    await sheet.getByRole("button", { name: "Use default goal" }).click();
    await expect(sheet.locator("[data-seed-message]")).toHaveText(
      "Using the default seeding goal.",
    );

    // Files tab.
    await sheet.getByRole("tab", { name: "Files" }).click();
    const filesPane = sheet.locator("[data-tab-pane='files']");
    await expect(filesPane.locator("[data-files-summary]")).toContainText("1 of 1 selected");
    await filesPane.getByRole("checkbox", { name: "Select all files" }).click();
    await expect(filesPane.locator("[data-files-summary]")).toContainText("0 of 1 selected");
    await filesPane.getByRole("button", { name: "Apply selection" }).click();
    await expect(filesPane.locator("[data-files-error]")).toHaveText("This field is required.");
    await filesPane.getByRole("checkbox", { name: "Select all files" }).click();
    await filesPane.getByRole("button", { name: "Apply selection" }).click();
    await expect(filesPane.locator("[data-files-message]")).toHaveText("File selection saved.");

    // Peers tab.
    await sheet.getByRole("tab", { name: "Peers" }).click();
    const peersPane = sheet.locator("[data-tab-pane='peers']");
    const peersGrid = peersPane.getByRole("grid", { name: "Connected peers" });
    await expect(peersGrid).toBeVisible();
    await expect(peersGrid.getByRole("gridcell", { name: /^198\.51\.100\./u })).toBeVisible();
    await expect(
      peersGrid.getByRole("gridcell", { name: "Swarm 0.1.0", exact: true }),
    ).toBeVisible();
    await expect(peersPane.getByRole("columnheader", { name: "Flags" })).toBeVisible();
    await expect(peersGrid.getByRole("gridcell", { name: /Outbound, Seeder/u })).toBeVisible();
    await expect(
      peersGrid.getByRole("gridcell", { name: /^\d+ \/ \d+ \(\d+%\)$/u }).first(),
    ).toBeVisible();

    // Trackers tab: inline validation, add/remove/edit.
    await sheet.getByRole("tab", { name: "Trackers" }).click();
    const trackersPane = sheet.locator("[data-tab-pane='trackers']");
    await expect(trackersPane.getByLabel("Tracker 1")).toHaveValue(
      "udp://tracker.example.org:6969/announce",
    );
    await trackersPane
      .getByLabel("Add tracker")
      .fill("http://user:pass@tracker.example.org/announce");
    await trackersPane.getByRole("button", { name: "Add", exact: true }).click();
    await trackersPane.getByRole("button", { name: "Save trackers" }).click();
    await expect(trackersPane.locator("[data-trackers-error]")).toHaveText(
      "Credentials are not allowed in this address.",
    );
    await trackersPane
      .getByRole("button", { name: "Remove tracker http://user:pass@tracker.example.org/announce" })
      .click();
    await trackersPane.getByLabel("Tracker 1").fill("ftp://tracker.example.org/announce");
    await trackersPane.getByRole("button", { name: "Save trackers" }).click();
    await expect(trackersPane.locator("[data-trackers-error]")).toHaveText(
      "Only udp://, http://, and https:// addresses are supported.",
    );
    await trackersPane.getByLabel("Tracker 1").fill("udp://tracker.example.org:6969/announce");
    await trackersPane.getByLabel("Add tracker").fill("https://tracker2.example.org/announce");
    await trackersPane.getByRole("button", { name: "Add", exact: true }).click();
    await trackersPane.getByRole("button", { name: "Save trackers" }).click();
    await expect(trackersPane.locator("[data-trackers-message]")).toHaveText("Trackers saved.");
    await expect(trackersPane.getByLabel("Tracker 2")).toHaveValue(
      "https://tracker.example.org/announce",
    );
    await expect(trackersPane.getByLabel("Tracker 3")).toHaveValue(
      "https://tracker2.example.org/announce",
    );
    await expect(trackersPane.locator("[data-tracker-status='working']").first()).toContainText(
      "Working",
    );
    await trackersPane.getByLabel("Add tracker").fill("https://invalid.example.org/announce");
    await trackersPane.getByRole("button", { name: "Add", exact: true }).click();
    await trackersPane.getByRole("button", { name: "Save trackers" }).click();
    await expect(trackersPane.locator("[data-tracker-status='error']")).toContainText(
      "The tracker host could not be resolved.",
    );
    await trackersPane
      .getByRole("button", { name: "Remove tracker https://invalid.example.org/announce" })
      .click();
    await trackersPane
      .getByRole("button", { name: "Remove tracker https://tracker2.example.org/announce" })
      .click();
    await trackersPane.getByRole("button", { name: "Save trackers" }).click();
    await expect(trackersPane.locator("[data-trackers-message]")).toHaveText("Trackers saved.");
    await expect(trackersPane.getByLabel("Tracker 3")).toHaveCount(0);

    // Pieces tab.
    await sheet.getByRole("tab", { name: "Pieces" }).click();
    const piecesPane = sheet.locator("[data-tab-pane='pieces']");
    await expect(piecesPane.locator("[data-pieces-summary]")).toContainText(
      "of 512 pieces present",
    );
    await expect(piecesPane.locator("[data-pieces-availability]")).toContainText(
      "pieces are available from connected peers",
    );
    const pieceMap = piecesPane.getByRole("img", { name: "Piece availability map" });
    await expect(pieceMap).toBeVisible();
    await expect(pieceMap.locator("canvas")).toBeVisible();

    // Speed tab: per-torrent limits.
    await sheet.getByRole("tab", { name: "Speed" }).click();
    const speedPane = sheet.locator("[data-tab-pane='speed']");
    await expect(
      speedPane.getByRole("img", { name: "Speed history for this torrent" }),
    ).toBeVisible();
    await speedPane.getByLabel("Download limit (KiB/s)").fill("64");
    await speedPane.getByLabel("Upload limit (KiB/s)").fill("32");
    await speedPane.getByRole("button", { name: "Save limits" }).click();
    await expect(speedPane.locator("[data-speed-message]")).toHaveText("Speed limits saved.");
    await speedPane.getByLabel("Download limit (KiB/s)").fill("1.5");
    await speedPane.getByRole("button", { name: "Save limits" }).click();
    await expect(speedPane.getByLabel("Download limit (KiB/s)")).toHaveAttribute(
      "aria-invalid",
      "true",
    );
    await expect(speedPane.getByText("Enter a whole number.")).toBeVisible();
    await speedPane.getByRole("button", { name: "Use session limits" }).click();
    await expect(speedPane.locator("[data-speed-message]")).toHaveText(
      "Using session speed limits.",
    );
    await expect(speedPane.getByLabel("Download limit (KiB/s)")).toHaveValue("");

    await sheet.getByRole("button", { name: "Refresh details" }).click();
    await expect(sheet.locator("[data-details-loading]")).toHaveCount(0);
    await sheet.getByRole("button", { name: "Close torrent details" }).click();
    await expect(sheet).toBeHidden();
  });

  test("creates a torrent, validates inputs inline, and adds the result to the queue", async ({
    page,
  }) => {
    await openApp(page);
    await page.getByRole("button", { name: "Create torrent" }).click();
    const dialog = page.getByRole("dialog", { name: "Create torrent" });

    await dialog.getByRole("button", { name: "Create torrent", exact: true }).click();
    await expect(dialog.getByLabel("File or folder path")).toHaveAttribute("aria-invalid", "true");
    await expect(
      dialog.getByText("Enter an absolute folder path without '..' segments."),
    ).toBeVisible();

    await dialog.getByLabel("File or folder path").fill("/home/demo/media/Example Album");
    await dialog.getByLabel("Torrent name").fill("Example Album");
    await dialog
      .getByLabel("Trackers")
      .fill("udp://tracker.example.org:6969/announce\nhttps://tracker.example.org/announce");
    await dialog.getByLabel("Piece length (KiB)").fill("300");
    await dialog.getByLabel("Output .torrent file").fill("/home/demo/Example Album.torrent");
    const privateTorrent = dialog.getByRole("checkbox", { name: "Private torrent" });
    await expect(privateTorrent).not.toBeChecked();
    await privateTorrent.check();
    await dialog.getByRole("button", { name: "Create torrent", exact: true }).click();
    await expect(dialog.getByLabel("Piece length (KiB)")).toHaveAttribute("aria-invalid", "true");
    await expect(dialog.getByText("Value is out of range.")).toBeVisible();

    await dialog.getByLabel("Piece length (KiB)").fill("256");
    await dialog.getByRole("button", { name: "Create torrent", exact: true }).click();
    const result = dialog.locator("[data-create-result]");
    await expect(result).toBeVisible();
    await expect(result).toContainText("across 3 files");
    await expect(result.locator("[data-created-output]")).toHaveText(
      "/home/demo/Example Album.torrent",
    );
    const hash = await result.locator("[data-created-hash]").textContent();
    expect(hash).toMatch(/^[0-9a-f]{40}$/u);
    await expect(result.locator("[data-created-magnet]")).toContainText(`urn:btih:${hash ?? ""}`);

    await dialog.getByRole("button", { name: "Add to queue" }).click();
    await expect(dialog).toBeHidden();
    await expect(page.locator("[data-torrent-status]")).toHaveText("Added Example Album.");
    await expect(queue(page).getByRole("gridcell", { name: "Example Album" })).toBeVisible();

    await selectTorrent(page, "Example Album");
    await openDetails(page);
    const sheet = detailsSheet(page);
    await sheet.getByRole("tab", { name: "Files" }).click();
    await expect(sheet.locator("[data-files-summary]")).toContainText("3 of 3 selected");
    for (const path of [
      "Example Album/part-1.bin",
      "Example Album/part-2.bin",
      "Example Album/README.txt",
    ]) {
      await expect(sheet.getByRole("checkbox", { name: path })).toBeChecked();
    }
  });

  test("validates and saves every settings section with inline errors", async ({ page }) => {
    await openApp(page);
    await page
      .getByRole("navigation", { name: "Primary navigation" })
      .getByRole("button", { name: "Settings" })
      .click();
    await expect(page).toHaveURL(/\/settings$/u);
    await expect(page.getByTestId("settings-screen")).toBeVisible();
    await expect(page.getByTestId("settings-loading")).toHaveCount(0);

    // Connection: port, proxy scheme/credentials, and interface binding.
    const connection = await settingsSection(page, "connection");
    const port = connection.getByLabel("Listening port");
    const proxy = connection.getByLabel("SOCKS5 proxy");
    const iface = connection.getByLabel("Network interface");
    const connectionSave = connection.getByRole("button", { name: "Save", exact: true });

    await port.fill("70000");
    await connectionSave.click();
    await expect(port).toHaveAttribute("aria-invalid", "true");
    await expect(connection.getByText("Value is out of range.")).toBeVisible();

    await port.fill("51413");
    await proxy.fill("http://proxy.example.org:1080");
    await connectionSave.click();
    await expect(proxy).toHaveAttribute("aria-invalid", "true");
    await expect(
      connection.getByText("Only socks5:// and socks5h:// addresses are supported."),
    ).toBeVisible();

    await proxy.fill("socks5://user:secret@proxy.example.org:1080");
    await connectionSave.click();
    await expect(
      connection.getByText("Credentials are not allowed in this address."),
    ).toBeVisible();

    await proxy.fill("socks5h://proxy.example.org:1080");
    const killSwitch = connection.getByRole("switch", { name: "Kill switch" });
    await killSwitch.click();
    await connectionSave.click();
    await expect(
      connection.getByText("Select a network interface to use the kill switch."),
    ).toBeVisible();

    await iface.fill("eth0");
    await connectionSave.click();
    await expect(page.getByTestId("settings-status-connection")).toHaveText("Saved.");
    await expect(port).not.toHaveAttribute("aria-invalid", "true");
    await expect(proxy).not.toHaveAttribute("aria-invalid", "true");

    // Reload the settings screen from the mock backend to confirm persistence.
    const nav = page.getByRole("navigation", { name: "Primary navigation" });
    await nav.getByRole("button", { name: "Torrents" }).click();
    await expect(page).toHaveURL(/\/$/u);
    await nav.getByRole("button", { name: "Settings" }).click();
    await expect(page.getByTestId("settings-loading")).toHaveCount(0);
    const savedConnection = await settingsSection(page, "connection");
    await expect(savedConnection.getByRole("switch", { name: "Kill switch" })).toHaveAttribute(
      "aria-checked",
      "true",
    );
    await expect(savedConnection.getByLabel("Network interface")).toHaveValue("eth0");
    await expect(savedConnection.getByLabel("SOCKS5 proxy")).toHaveValue(
      "socks5h://proxy.example.org:1080",
    );

    // BitTorrent toggles.
    const bittorrent = await settingsSection(page, "bittorrent");
    await bittorrent.getByRole("switch", { name: "Enable UPnP port forwarding" }).click();
    await bittorrent.getByRole("button", { name: "Save", exact: true }).click();
    await expect(page.getByTestId("settings-status-bittorrent")).toHaveText("Saved.");

    // Speed limits and the weekly schedule.
    const speed = await settingsSection(page, "speed");
    const downloads = speed.getByLabel("Download (KiB/s)");
    const uploads = speed.getByLabel("Upload (KiB/s)");
    await downloads.first().fill("500");
    await uploads.first().fill("100");
    await speed.getByRole("button", { name: "Save", exact: true }).click();
    await expect(page.getByTestId("settings-status-speed")).toHaveText("Saved.");

    await speed.getByRole("switch", { name: "Enable alternate-speed schedule" }).click();
    for (const day of ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"]) {
      await speed.getByRole("checkbox", { name: day }).click();
    }
    await speed.getByRole("button", { name: "Save", exact: true }).click();
    await expect(speed.getByText("This field is required.")).toBeVisible();

    await speed.getByRole("checkbox", { name: "Mon" }).click();
    await speed.getByLabel("Start (HH:MM)").fill("25:00");
    await speed.getByRole("button", { name: "Save", exact: true }).click();
    await expect(speed.getByLabel("Start (HH:MM)")).toHaveAttribute("aria-invalid", "true");
    await expect(speed.getByText("Enter a time between 00:00 and 23:59.")).toBeVisible();
    await speed.getByLabel("Start (HH:MM)").fill("01:00");
    await speed.getByLabel("End (HH:MM)").fill("08:00");
    await speed.getByRole("button", { name: "Save", exact: true }).click();
    await expect(page.getByTestId("settings-status-speed")).toHaveText("Saved.");

    // Queue limits.
    const queueSection = await settingsSection(page, "queue");
    await queueSection.getByLabel("Maximum active downloads").fill("0");
    await queueSection.getByRole("button", { name: "Save", exact: true }).click();
    await expect(queueSection.getByLabel("Maximum active downloads")).toHaveAttribute(
      "aria-invalid",
      "true",
    );
    await expect(queueSection.getByText("Must be greater than zero.")).toBeVisible();
    await queueSection.getByLabel("Maximum active downloads").fill("2");
    await queueSection.getByLabel("Maximum active seeds").fill("4");
    await queueSection.getByRole("button", { name: "Save", exact: true }).click();
    await expect(page.getByTestId("settings-status-queue")).toHaveText("Saved.");

    // Seeding goals.
    const seeding = await settingsSection(page, "seeding");
    await seeding.getByLabel("Ratio goal").fill("0");
    await seeding.getByRole("button", { name: "Save", exact: true }).click();
    await expect(seeding.getByText("Must be greater than zero.")).toBeVisible();
    await seeding.getByLabel("Ratio goal").fill("1.5");
    await seeding.getByLabel("Time goal (minutes)").fill("60");
    await seeding.getByRole("button", { name: "Save", exact: true }).click();
    await expect(page.getByTestId("settings-status-seeding")).toHaveText("Saved.");

    // Completion actions.
    const completion = await settingsSection(page, "completion");
    await completion.getByRole("switch", { name: "Run a program" }).click();
    await completion.getByRole("button", { name: "Save", exact: true }).click();
    await expect(completion.getByLabel("Program")).toHaveAttribute("aria-invalid", "true");
    await expect(completion.getByText("This field is required.")).toBeVisible();
    await completion.getByLabel("Program").fill("/usr/bin/notify-send");
    await completion.getByLabel("Arguments").fill("--urgency low");
    await completion.getByRole("button", { name: "Save", exact: true }).click();
    await expect(page.getByTestId("settings-status-completion")).toHaveText("Saved.");
    await completion.getByRole("switch", { name: "Show a notification" }).click();
    await completion.getByRole("button", { name: "Save", exact: true }).click();
    await expect(page.getByTestId("settings-status-completion")).toHaveText("Saved.");

    // Paths and watch folder.
    const paths = await settingsSection(page, "paths");
    const pathsForm = paths.locator("form[data-settings-subsection='paths']");
    const watchForm = paths.locator("form[data-settings-subsection='watch']");
    await pathsForm.getByLabel("Default download folder").fill("relative/downloads");
    await pathsForm.getByRole("button", { name: "Save", exact: true }).click();
    await expect(pathsForm.getByLabel("Default download folder")).toHaveAttribute(
      "aria-invalid",
      "true",
    );
    await expect(
      pathsForm.getByText("Enter an absolute folder path without '..' segments."),
    ).toBeVisible();
    await pathsForm.getByLabel("Default download folder").fill("/home/demo/Downloads");
    await pathsForm.getByRole("button", { name: "Save", exact: true }).click();
    await expect(page.getByTestId("settings-status-paths")).toHaveText("Saved.");

    await watchForm.getByRole("switch", { name: "Watch a folder for .torrent files" }).click();
    await watchForm.getByRole("button", { name: "Save", exact: true }).click();
    await expect(watchForm.getByLabel("Watch folder")).toHaveAttribute("aria-invalid", "true");
    await expect(watchForm.getByText("This field is required.")).toBeVisible();
    await watchForm.getByLabel("Watch folder").fill("/home/demo/watch");
    await watchForm.getByLabel("Save watched torrents to").fill("/home/demo/watch-out");
    await watchForm.getByRole("button", { name: "Save", exact: true }).click();
    await expect(page.getByTestId("settings-status-watch")).toHaveText("Saved.");

    // Appearance applies immediately and survives a reload.
    const appearance = await settingsSection(page, "appearance");
    await appearance.getByRole("radio", { name: "Dark" }).check();
    await expect(page.getByTestId("settings-status-appearance")).toHaveText("Saved.");
    await expect(page.locator("html")).toHaveAttribute("data-theme", "dark");
    await appearance.getByRole("radio", { name: "Compact" }).check();
    await expect(page.locator("html")).toHaveAttribute("data-density", "compact");
    await page.reload();
    await expect(page.getByTestId("settings-screen")).toBeVisible();
    await expect(page.locator("html")).toHaveAttribute("data-theme", "dark");
    await expect(page.locator("html")).toHaveAttribute("data-density", "compact");

    // Advanced tuning.
    const advanced = await settingsSection(page, "advanced");
    await advanced.getByLabel("Pending incoming handshake checks").fill("5");
    await advanced.getByRole("button", { name: "Save", exact: true }).click();
    await expect(advanced.getByText("Value is out of range.")).toBeVisible();
    await advanced.getByLabel("Pending incoming handshake checks").fill("2048");
    await advanced.getByRole("button", { name: "Save", exact: true }).click();
    await expect(page.getByTestId("settings-status-advanced")).toHaveText("Saved.");
  });

  test("shows UDP trackers as disabled under a SOCKS5 proxy", async ({ page }) => {
    await openApp(page, "/settings");
    await expect(page.getByTestId("settings-loading")).toHaveCount(0);
    const connection = await settingsSection(page, "connection");
    await connection.getByLabel("SOCKS5 proxy").fill("socks5h://proxy.example.org:1080");
    await connection.getByRole("button", { name: "Save", exact: true }).click();
    await expect(page.getByTestId("settings-status-connection")).toHaveText("Saved.");

    await page
      .getByRole("navigation", { name: "Primary navigation" })
      .getByRole("button", { name: "Torrents" })
      .click();
    await expect(page).toHaveURL(/\/$/u);
    await addMagnet(page, HASH_ALPHA, "Proxied", ["udp://tracker.example.org:6969/announce"]);
    await selectTorrent(page, "Proxied");
    await openDetails(page);
    const sheet = detailsSheet(page);
    await sheet.getByRole("tab", { name: "Trackers" }).click();
    const trackersPane = sheet.locator("[data-tab-pane='trackers']");
    await expect(trackersPane.locator("[data-tracker-status='disabled']")).toContainText(
      "UDP trackers are disabled while a SOCKS5 proxy is configured.",
    );
    await sheet.getByRole("button", { name: "Close torrent details" }).click();
    await expect(sheet).toBeHidden();
  });

  test("deletes a label from settings and updates torrents on return", async ({ page }) => {
    await openApp(page);
    await addMagnet(page, HASH_DELETE_LABEL, "Labeled");
    await selectTorrent(page, "Labeled");
    await toolbarButton(page, "Labels").click();
    const labelDialog = page.getByRole("dialog", { name: "Labels" });
    await labelDialog.getByLabel("Labels").fill("linux, archive");
    await labelDialog.getByRole("button", { name: "Apply labels" }).click();
    await expect(labelDialog).toBeHidden();

    const nav = page.getByRole("navigation", { name: "Primary navigation" });
    await nav.getByRole("button", { name: "Settings" }).click();
    await expect(page).toHaveURL(/\/settings$/u);
    await expect(page.getByTestId("settings-loading")).toHaveCount(0);
    const labelsSection = page.getByTestId("settings-section-labels");
    await expect(labelsSection.locator("li[data-label='linux']")).toContainText("1 torrent");
    await expect(labelsSection.locator("li[data-label='archive']")).toContainText("1 torrent");
    await labelsSection.getByRole("button", { name: "Delete label linux" }).click();
    await expect(page.getByTestId("settings-status-labels")).toHaveText("Deleted label linux.");
    await expect(labelsSection.locator("li[data-label='linux']")).toHaveCount(0);
    await expect(labelsSection.locator("li[data-label='archive']")).toBeVisible();

    await nav.getByRole("button", { name: "Torrents" }).click();
    await expect(page).toHaveURL(/\/$/u);
    const row = queue(page)
      .getByRole("row")
      .filter({ has: page.getByRole("gridcell", { name: "Labeled", exact: true }) });
    await expect(row.getByRole("gridcell", { name: "archive", exact: true })).toBeVisible();
  });
});

test.describe("phase 3 accessibility", () => {
  test("axe: torrents list, add dialog preview, details sheet, and create dialog", async ({
    page,
  }) => {
    await openApp(page);
    await addMagnet(page, HASH_ALPHA, "Ubuntu 24.04.2 Desktop", [
      "udp://tracker.example.org:6969/announce",
    ]);
    await selectTorrent(page, "Ubuntu 24.04.2 Desktop");
    let results = await new AxeBuilder({ page }).analyze();
    expect(results.violations).toEqual([]);

    await page.getByRole("button", { name: "Add torrent" }).click();
    const add = addDialog(page);
    await add.getByRole("button", { name: "Preview" }).click();
    await expect(add.locator("[data-file-error]")).toHaveText("This field is required.");
    results = await new AxeBuilder({ page }).analyze();
    expect(results.violations).toEqual([]);
    await add.locator('input[type="file"]').setInputFiles({
      name: "single.torrent",
      mimeType: "application/x-bittorrent",
      buffer: mockTorrentMarker({
        hash: HASH_DROPPED_FILE,
        name: "Single File",
        files: [{ path: "single.bin", length: 4096 }],
      }),
    });
    await add.getByRole("button", { name: "Add torrent", exact: true }).click();
    await expect(add.locator("[data-add-error]")).toHaveText(
      "Preview the torrent before adding it.",
    );
    results = await new AxeBuilder({ page }).analyze();
    expect(results.violations).toEqual([]);
    await add.getByRole("button", { name: "Cancel" }).click();
    await expect(add).toBeHidden();

    await openDetails(page);
    results = await new AxeBuilder({ page }).analyze();
    expect(results.violations).toEqual([]);
    await detailsSheet(page).getByRole("tab", { name: "Speed" }).click();
    results = await new AxeBuilder({ page }).analyze();
    expect(results.violations).toEqual([]);
    await detailsSheet(page).getByRole("button", { name: "Close torrent details" }).click();

    await page.getByRole("button", { name: "Create torrent" }).click();
    const create = page.getByRole("dialog", { name: "Create torrent" });
    await create.getByRole("button", { name: "Create torrent", exact: true }).click();
    await expect(
      create.getByText("Enter an absolute folder path without '..' segments."),
    ).toBeVisible();
    results = await new AxeBuilder({ page }).analyze();
    expect(results.violations).toEqual([]);
  });

  test("axe: settings with inline validation errors", async ({ page }) => {
    await openApp(page, "/settings");
    await expect(page.getByTestId("settings-loading")).toHaveCount(0);
    const connection = page.getByTestId("settings-section-connection");
    await connection.getByLabel("Listening port").fill("70000");
    await connection.getByRole("button", { name: "Save", exact: true }).click();
    await expect(connection.getByText("Value is out of range.")).toBeVisible();
    const results = await new AxeBuilder({ page }).analyze();
    expect(results.violations).toEqual([]);
  });
});
