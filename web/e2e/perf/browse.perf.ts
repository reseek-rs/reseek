import { expect, test } from "@playwright/test";

import { wideBrowse } from "../support/fakes";
import { visit } from "../support/login";
import { fling } from "../support/perf/fling";
import { scenario, UNSLOWED } from "../support/perf/scenario";

test("flings through a long browse tree at sixty frames a second", async ({ page }) => {
  await wideBrowse(page, 5000);
  await visit(page, "/users/carol/shares");
  const tree = page.getByRole("treegrid", { name: "Shared folders" });
  await expect(tree.locator("[role=rowgroup] [role=row]").first()).toBeVisible();
  await page.getByRole("button", { name: "Expand all" }).click();
  await expect(tree.getByText("1.flac").first()).toBeVisible();
  const numbers = await scenario(
    page,
    "browse fling",
    async (probe) => void (await probe.frames("fling", () => fling(tree))),
    UNSLOWED
  );
  expect(numbers.flingTaskMsPerFrame).toBeLessThan(1000 / 60);
});
