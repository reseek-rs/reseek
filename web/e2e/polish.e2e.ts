import { expect, test } from "@playwright/test";

import { fakeBrowse, fakeSearch, SEARCH_ID } from "./support/fakes";
import { open, visit } from "./support/login";

test("shows search results as a tree and as a list walked by key", async ({ page }) => {
  await fakeSearch(page);
  await visit(page, "/dashboard");
  await open(page, `/searches/${SEARCH_ID}`);
  const crumbs = page.getByRole("navigation", { name: "Breadcrumb" });
  await expect(crumbs).toContainText("Search");
  await expect(crumbs).toContainText("album");

  // one tree: a line per user, their folders under the chain they share
  const tree = page.getByRole("treegrid", { name: "Search results" });
  const user = (name: string) => tree.locator(`[data-line="folder:user:0:${name}"]`);
  await expect(user("alice")).toBeVisible();
  await expect(tree.getByRole("button", { name: "Close @@a\\Music" })).toBeVisible();
  await expect(tree.getByText("01 One.flac")).toBeVisible();

  // a filter token keeps only what it matches, and the clear button empties the box
  const filter = page.getByLabel("Filter files", { exact: true });
  await filter.fill("type:mp3");
  await expect(tree.getByText("03 Three.mp3")).toBeVisible();
  await expect(user("bob")).toHaveCount(0);
  await page.getByRole("button", { name: "Clear", exact: true }).click();
  await expect(filter).toHaveValue("");
  await expect(user("bob")).toBeVisible();

  // the list: one row per file, walked with the keys
  await page.getByRole("radio", { name: "List" }).click();
  const grid = page.getByRole("treegrid", { name: "Search results" });
  await expect(grid.locator("[role=row][data-line]")).toHaveCount(5);
  await grid.focus();
  await page.keyboard.press("ArrowDown");
  await page.keyboard.press("ArrowDown");
  await page.keyboard.press("Shift+Space");
  const active = await grid.getAttribute("aria-activedescendant");
  await expect(page.locator(`#${active}`)).toContainText("02 Two.flac");
  await expect(grid.locator('[aria-selected="true"]')).toHaveCount(1);
  // sorting by file name keeps the selection on its file
  await grid.getByRole("button", { name: "File", exact: true }).click();
  await expect(grid.locator('[aria-selected="true"]')).toContainText("02 Two.flac");

  // the choice of view is remembered
  await page.reload();
  await expect(page.getByRole("radio", { name: "List" })).toBeChecked();
});

test("browses a user, finds a folder by typing and shows where it is", async ({ page }) => {
  await fakeBrowse(page);
  await visit(page, "/users/carol/shares");
  const tree = page.getByRole("treegrid", { name: "Shared folders" });
  const bootlegs = tree.locator('[data-line$="Bootlegs"]');
  await expect(bootlegs).toBeVisible();
  await tree.focus();
  await page.keyboard.type("bo");
  await expect(bootlegs).toHaveAttribute("data-focused", "true");
  const crumbs = page.getByRole("navigation", { name: "Breadcrumb" });
  await expect(crumbs).toContainText("carol");
  await expect(crumbs).toContainText("Bootlegs");
  // a step back up goes to that folder's line
  await crumbs.getByRole("button", { name: "Music" }).click();
  const active = await tree.getAttribute("aria-activedescendant");
  await expect(page.locator(`#${active}`)).toHaveAttribute("data-line", "folder:@@c\\Music");
  // carol is remembered under the search box
  await open(page, "/searches");
  const shares = page.getByRole("list", { name: "Recently browsed" }).getByRole("link");
  await expect(shares).toHaveText("carol");
  await shares.click();
  await expect(page).toHaveURL(/#\/users\/carol\/shares$/);
});
