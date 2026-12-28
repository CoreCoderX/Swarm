import AxeBuilder from "@axe-core/playwright";
import { expect, test, type Page } from "@playwright/test";

type Theme = "light" | "dark" | "amoled";
type Density = "comfortable" | "compact";
type Direction = "ltr" | "rtl";

interface Appearance {
  theme?: Theme;
  density?: Density;
  dir?: Direction;
}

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
});

test.describe("component gallery visual baselines", () => {
  const sections: readonly string[] = ["foundations"];

  for (const section of sections) {
    test(`${section}: light comfortable ltr`, async ({ page }) => {
      await openGallery(page, { theme: "light", density: "comfortable", dir: "ltr" });
      await expect(page.locator(`[data-gallery-section="${section}"]`)).toHaveScreenshot(
        `${section}-light-comfortable.png`,
        { animations: "disabled" },
      );
    });
  }

  test("page: dark compact ltr", async ({ page }) => {
    await openGallery(page, { theme: "dark", density: "compact", dir: "ltr" });
    await expect(page.locator("[data-gallery-root]")).toHaveScreenshot("page-dark-compact.png", {
      animations: "disabled",
      maxDiffPixelRatio: 0.02,
    });
  });

  test("page: amoled comfortable rtl", async ({ page }) => {
    await openGallery(page, { theme: "amoled", density: "comfortable", dir: "rtl" });
    await expect(page.locator("[data-gallery-root]")).toHaveScreenshot("page-amoled-rtl.png", {
      animations: "disabled",
      maxDiffPixelRatio: 0.02,
    });
  });
});
