import { expect, type Locator, type Page, test } from "@playwright/test";

import type { Schemas } from "../src/lib/api/client";
import {
  carolShares,
  dir,
  fakeConnected,
  fakeDownloadList,
  transfer,
  userDownloads
} from "./support/fakes";
import { open, visit } from "./support/login";

const MUSIC = "@@c\\Music";
const tracks = (prefix: string, n: number) =>
  Array.from({ length: n }, (_, k) => `${prefix}${String(k + 1).padStart(2, "0")}.flac`);

/**
 * Answers a browse of carol's shares: Music with Albums of thirty tracks, Bootlegs of three and
 * Deep\CD1 of forty
 */
const fakeShare = (page: Page) =>
  carolShares(page, [
    dir(MUSIC, []),
    dir(`${MUSIC}\\Albums`, tracks("A", 30)),
    dir(`${MUSIC}\\Bootlegs`, tracks("B", 3)),
    dir(`${MUSIC}\\Deep`, []),
    dir(`${MUSIC}\\Deep\\CD1`, tracks("D", 40))
  ]);

/** A line by its key, its backslashes escaped for the selector */
const line = (tree: Locator, key: string) =>
  tree.locator(`[data-line="${key.replaceAll("\\", "\\\\")}"]`);

/** The line of a folder of carol's music, or of one of its files */
const folder = (tree: Locator, path: string) => line(tree, `folder:${MUSIC}${path}`);
const fileLine = (tree: Locator, path: string) => line(tree, `${MUSIC}${path}`);

/** Opens carol's Shares tab, the tree drawn */
const browseCarol = async (page: Page, opened?: string) => {
  await fakeShare(page);
  await visit(page, "/users/carol/shares");
  if (opened) await open(page, `/users/carol/shares?path=${encodeURIComponent(opened)}`);
  const tree = page.getByRole("treegrid", { name: "Shared folders" });
  await expect(folder(tree, "")).toBeVisible();
  return tree;
};

test("a folder opens in place with its files under it", async ({ page }) => {
  const tree = await browseCarol(page);
  const albums = folder(tree, "\\Albums");
  await expect(fileLine(tree, "\\Albums\\A01.flac")).toHaveCount(0);
  await albums.click();
  const first = fileLine(tree, "\\Albums\\A01.flac");
  await expect(first).toBeVisible();
  // the folder's files come right after its line, before the next folder's
  const keys = await tree
    .locator("[role=rowgroup] [data-line]")
    .evaluateAll((lines) => lines.map((l) => l.getAttribute("data-line")));
  const at = keys.indexOf(`folder:${MUSIC}\\Albums`);
  expect(keys[at + 1]).toBe(`${MUSIC}\\Albums\\A01.flac`);
  // and closes again from its line
  await albums.click();
  await expect(first).toHaveCount(0);
});

test("Shift-click ticks a range across two folders, and the bar counts it", async ({ page }) => {
  const tree = await browseCarol(page);
  await folder(tree, "\\Bootlegs").click();
  await folder(tree, "\\Albums").click();
  const tick = (path: string) => fileLine(tree, path).getByRole("checkbox");
  // the end of Albums and the start of Bootlegs, at the foot of the tree
  await tree.evaluate((box) => (box.scrollTop = box.scrollHeight));
  await tick("\\Albums\\A29.flac").click();
  await tick("\\Bootlegs\\B02.flac").click({ modifiers: ["Shift"] });
  // A29, A30, then Bootlegs' B01 and B02: the folder line between is no row of its own
  const bar = page.getByRole("toolbar", { name: "Selected files" });
  await expect(bar).toContainText("4 files");
  await expect(folder(tree, "\\Bootlegs").getByRole("checkbox")).toHaveAttribute(
    "data-state",
    "indeterminate"
  );
});

test("a link to a folder opens the tree down to it and goes to its line", async ({ page }) => {
  const tree = await browseCarol(page, `${MUSIC}\\Deep\\CD1`);
  await expect(fileLine(tree, "\\Deep\\CD1\\D01.flac")).toBeVisible();
  const active = await tree.getAttribute("aria-activedescendant");
  await expect(page.locator(`#${active}`)).toHaveAttribute(
    "data-line",
    `folder:${MUSIC}\\Deep\\CD1`
  );
  const crumbs = page.getByRole("navigation", { name: "Breadcrumb" });
  await expect(crumbs).toContainText("CD1");
});

test("a file downloaded from its row shows it queued, then done", async ({ page }) => {
  await fakeConnected(page);
  // the daemon's list of downloads, which the test fills
  let downloads: Schemas["Transfer"][] = [];
  await fakeDownloadList(page, () => (downloads.length ? [userDownloads("carol", downloads)] : []));
  await page.route("**/api/v0/transfers/downloads/jobs", (route) =>
    route.fulfill({
      json: { id: "j", groups: [{ username: "carol", enqueued: [], failures: [], error: null }] }
    })
  );
  const tree = await browseCarol(page);
  await folder(tree, "\\Bootlegs").click();
  const row = fileLine(tree, "\\Bootlegs\\B01.flac");
  await row.getByRole("button", { name: "Actions for B01.flac" }).click();
  await page.getByRole("menuitem", { name: "Download" }).click();
  // at once, before the daemon lists it
  await expect(row).toContainText("Queued");

  // the daemon lists it finished, and the screen reads the list again
  const done = transfer(`${MUSIC}\\Bootlegs\\B01.flac`, "Completed, Succeeded", 1000, "carol");
  downloads = [{ ...done, id: "d1", percentComplete: 100, bytesTransferred: 1000 }];
  await page.mouse.move(0, 0);
  await page.evaluate(() => document.dispatchEvent(new Event("visibilitychange")));
  await expect(row.getByLabel("Downloaded")).toBeVisible();
});

test("Ctrl-click on a folder's arrow opens or closes every folder inside it too", async ({
  page
}) => {
  const tree = await browseCarol(page);
  const track = fileLine(tree, "\\Deep\\CD1\\D01.flac");
  await tree.getByRole("button", { name: "Open Deep" }).click({ modifiers: ["Control"] });
  await expect(track).toBeVisible();
  await tree.getByRole("button", { name: "Close Deep" }).click({ modifiers: ["Control"] });
  await expect(folder(tree, "\\Deep\\CD1")).toHaveCount(0);
  // a plain click opens Deep alone, its CD1 closed with it
  await tree.getByRole("button", { name: "Open Deep" }).click();
  await expect(folder(tree, "\\Deep\\CD1")).toBeVisible();
  await expect(track).toHaveCount(0);
});

test("the breadcrumb hands over between a user's tabs and leaves no steps behind", async ({
  page
}) => {
  await fakeShare(page);
  await visit(page, "/users/carol");
  const crumbs = page.getByRole("navigation", { name: "Breadcrumb" }).getByRole("listitem");
  await expect(crumbs).toHaveText(["Users", "carol"]);
  await page.getByRole("link", { name: "Shares", exact: true }).last().click();
  const tree = page.getByRole("treegrid", { name: "Shared folders" });
  await folder(tree, "\\Deep").click();
  await folder(tree, "\\Deep\\CD1").click();
  await expect(crumbs).toHaveText(["Users", "carol", "Shares", "@@c", "Music", "Deep", "CD1"]);
  await page.getByRole("link", { name: "Downloads" }).first().click();
  await expect(crumbs).toHaveText(["Downloads"]);
});
