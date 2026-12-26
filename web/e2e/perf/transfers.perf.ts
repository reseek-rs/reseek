import { expect, type Page } from "@playwright/test";

import { visit } from "../support/login";
import { fling } from "../support/perf/fling";
import { scenario } from "../support/perf/scenario";
import { test } from "../support/scale/stream";
import { manyDownloads } from "../support/scale/transfers";

/** How long the moving downloads are watched */
const WATCHED_MS = 10_000;

const table = (page: Page) => page.getByRole("treegrid", { name: "Downloads" });

test.beforeEach(async ({ page, stream }) => {
  await manyDownloads(page, stream);
  await visit(page, "/downloads");
  await expect(table(page).locator("[role=rowgroup] [role=row]").first()).toBeVisible();
});

test("fifty of 5,000 downloads move, in the order they came", async ({ page }) => {
  await scenario(page, "transfers progress", (probe) => probe.during("progress", WATCHED_MS));
});

test("fifty of 5,000 downloads move, sorted by speed", async ({ page }) => {
  const speed = table(page).getByRole("columnheader", { name: "Speed" });
  await speed.getByRole("button", { name: "Speed" }).click();
  await expect(speed).toHaveAttribute("aria-sort", /ending$/);
  await scenario(page, "transfers progress by speed", (probe) =>
    probe.during("progress", WATCHED_MS)
  );
});

test("flings through 5,000 downloads", async ({ page }) => {
  await scenario(
    page,
    "transfers fling",
    async (probe) => void (await probe.frames("fling", () => fling(table(page))))
  );
});

test("selects all of 5,000 downloads", async ({ page }) => {
  await scenario(page, "transfers select all", (probe) =>
    probe.drawn("select", { all: '[role=treegrid] [role=row][aria-selected="true"]' }, () =>
      table(page).getByRole("checkbox", { name: "Select all" }).click()
    )
  );
});

test("types in the filter over 5,000 downloads", async ({ page }) => {
  const filter = page.getByRole("searchbox", { name: "Filter downloads" });
  await filter.focus();
  await scenario(page, "transfers filter typing", async (probe) => {
    await probe.frames("typing", async (counted) => {
      // a word typed and taken back, for as long as frames are counted
      while (!counted()) {
        await filter.pressSequentially("track 07", { delay: 60 });
        await filter.fill("");
      }
    });
  });
});
