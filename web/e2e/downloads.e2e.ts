import { expect, test } from "@playwright/test";

import { fakeDownloadList, transfer, userDownloads } from "./support/fakes";
import { visit } from "./support/login";

test("a filter on is named above the list, and Clear filters brings every row back", async ({
  page
}) => {
  const files = [
    transfer("@@a\\One\\moving.flac", "InProgress"),
    transfer("@@a\\One\\waiting.flac", "Queued, Remotely"),
    transfer("@@a\\One\\finished.flac")
  ];
  await fakeDownloadList(page, () => [userDownloads("alice", files)]);
  await visit(page, "/downloads");
  const table = page.getByRole("treegrid", { name: "Downloads" });
  const row = (name: string) => table.getByRole("row").filter({ hasText: name });
  const names = ["moving.flac", "waiting.flac", "finished.flac"];
  await expect(row("moving.flac")).toBeVisible();

  const state = page.getByRole("button", { name: "State" });
  const queued = page.getByRole("menuitemcheckbox", { name: /^Queued/ });
  await state.click();
  await queued.click();
  await expect(queued).toBeChecked();
  await page.keyboard.press("Escape");
  await expect(row("moving.flac")).toHaveCount(0);
  await expect(page.getByRole("button", { name: "Remove filter Queued" })).toBeVisible();

  // a filter that hides every row has its chip and one Clear filters
  await page.getByRole("searchbox", { name: "Filter downloads" }).fill("nothing-matches");
  await expect(page.getByRole("button", { name: /^Remove filter Matching/ })).toBeVisible();
  await expect(page.getByRole("button", { name: "Clear filters" })).toHaveCount(1);

  await page.getByRole("button", { name: "Clear filters" }).click();
  for (const name of names) await expect(row(name)).toBeVisible();
  await expect(page.getByRole("searchbox", { name: "Filter downloads" })).toHaveValue("");
  await expect(table).toBeFocused();
  await state.click();
  await expect(queued).not.toBeChecked();
});
