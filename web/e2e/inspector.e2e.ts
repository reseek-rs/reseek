import { expect, type Page, test } from "@playwright/test";

import { fakeBrowse, fakeConnected, fakeDownloads, fakeSearch, SEARCH_ID } from "./support/fakes";
import { open, visit } from "./support/login";

const pane = (page: Page) => page.getByRole("complementary", { name: "Details" });
/** The inspector as a docked pane or a sheet */
const INSPECTOR = "[data-inspector]";
const fileName = (page: Page) => pane(page).getByRole("heading", { level: 2 });

test.describe("on a wide screen", () => {
  test.use({ viewport: { width: 1280, height: 800 } });

  test("folds its sections, leaves out empty fields, remembers, and stays on its screen", async ({
    page
  }) => {
    await fakeDownloads(page);
    await visit(page, "/downloads");
    await page.getByRole("button", { name: "2.flac", exact: true }).click();

    // always in view: what the file is and what to do with it
    await expect(fileName(page)).toHaveText("2.flac");
    await expect(pane(page).getByText("Succeeded", { exact: true })).toBeVisible();
    await expect(pane(page).getByRole("button", { name: "Open", exact: true })).toBeVisible();

    const details = pane(page).getByRole("button", { name: "Details", exact: true });
    const technical = pane(page).getByRole("button", { name: "Technical", exact: true });
    await expect(details).toHaveAttribute("aria-expanded", "true");
    await expect(technical).toHaveAttribute("aria-expanded", "false");

    // an empty field is left out, with no dash in its place
    await expect(pane(page).getByText("Folder", { exact: true })).toBeVisible();
    await expect(pane(page).getByText("Attempts", { exact: true })).toHaveCount(0);
    await expect(pane(page).getByText("—", { exact: true })).toHaveCount(0);
    // the daemon behind these fakes has no such transfer, which History says at once
    await expect(pane(page).getByText(/^Could not read the history/)).toBeVisible();

    // the raw values are folded away, each with its copy button
    await technical.click();
    await expect(pane(page).getByText("Completed, Succeeded", { exact: true })).toBeVisible();
    await expect(pane(page).getByText("@@a\\Music\\Two\\2.flac", { exact: true })).toBeVisible();
    await expect(pane(page).getByRole("button", { name: "Copy remote path" })).toBeVisible();

    await details.click();
    await expect(pane(page).getByText("Folder", { exact: true })).toHaveCount(0);

    // each stays as it was left, on another file and after a reload
    await page.getByRole("button", { name: "3.flac", exact: true }).click();
    await expect(fileName(page)).toHaveText("3.flac");
    await expect(details).toHaveAttribute("aria-expanded", "false");
    await expect(technical).toHaveAttribute("aria-expanded", "true");
    await page.reload();
    await expect(pane(page)).toBeVisible();
    await expect(pane(page).getByText("No file selected")).toBeVisible();
    await page.getByRole("button", { name: "2.flac", exact: true }).click();
    await expect(details).toHaveAttribute("aria-expanded", "false");
    await expect(technical).toHaveAttribute("aria-expanded", "true");

    // a screen without the pane leaves it out, and it is back on the way back
    await open(page, "/dashboard");
    await expect(pane(page)).toHaveCount(0);
    await open(page, "/downloads");
    await expect(pane(page)).toBeVisible();
  });

  test("shows a search result, and the toolbar opens and closes it", async ({ page }) => {
    await fakeConnected(page);
    await fakeSearch(page);
    await visit(page, `/searches/${SEARCH_ID}`);
    await page.getByRole("radio", { name: "List" }).click();
    const grid = page.getByRole("treegrid", { name: "Search results" });
    await expect(grid.getByText("02 Two.flac")).toBeVisible();

    const toggle = page.locator("main").getByRole("button", { name: "Details", exact: true });
    await toggle.click();
    await expect(toggle).toHaveAttribute("aria-pressed", "true");
    await expect(pane(page).getByText("No file selected")).toBeVisible();

    await grid.focus();
    await page.keyboard.press("ArrowDown");
    await expect(fileName(page)).toHaveText("01 One.flac");
    await expect(pane(page).getByText("Upload speed", { exact: true })).toBeVisible();
    await expect(pane(page).getByRole("button", { name: "Download", exact: true })).toBeVisible();
    await page.keyboard.press("ArrowDown");
    await expect(fileName(page)).toHaveText("02 Two.flac");

    // the tree shows it too
    await page.getByRole("radio", { name: "Tree" }).click();
    const tree = page.getByRole("treegrid", { name: "Search results" });
    await tree.getByText("03 Three.mp3").click();
    await expect(fileName(page)).toHaveText("03 Three.mp3");

    await toggle.click();
    await expect(pane(page)).toBeHidden();
  });

  test("shows a browsed file", async ({ page }) => {
    await fakeConnected(page);
    await fakeBrowse(page);
    await visit(page, "/users/carol/shares");
    await page.locator('[data-line$="Bootlegs"]').click();
    await page.getByRole("treegrid", { name: "Shared folders" }).getByText("2.flac").click();
    await page.keyboard.press("i");
    await expect(fileName(page)).toHaveText("2.flac");
    await expect(pane(page).getByRole("button", { name: "Download", exact: true })).toBeVisible();
  });
});

test.describe("on a phone", () => {
  test.use({ viewport: { width: 390, height: 844 } });

  test("opens from a row as a sheet over the screen, closes with Escape and stays closed", async ({
    page
  }) => {
    await fakeSearch(page);
    await visit(page, `/searches/${SEARCH_ID}`);
    await page.getByRole("button", { name: "Actions for 01 One.flac" }).click();
    await page.getByRole("menuitem", { name: "Details" }).click();
    const sheet = page.getByRole("dialog", { name: "Details" });
    await expect(sheet.getByRole("heading", { name: "01 One.flac" })).toBeVisible();
    // the whole screen, the header under it
    await expect
      .poll(() => page.locator(INSPECTOR).boundingBox())
      .toEqual({ x: 0, y: 0, width: 390, height: 844 });
    const onTop = await page.evaluate(
      (selector) => !!document.elementFromPoint(100, 10)?.closest(selector),
      INSPECTOR
    );
    expect(onTop).toBe(true);
    await page.keyboard.press("Escape");
    await expect(sheet).toBeHidden();
    await page.reload();
    await expect(page.getByRole("button", { name: "Actions for 01 One.flac" })).toBeVisible();
    await expect(sheet).toHaveCount(0);
  });
});
