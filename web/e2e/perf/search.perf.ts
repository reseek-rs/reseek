import { expect } from "@playwright/test";

import { visit } from "../support/login";
import { fling } from "../support/perf/fling";
import { scenario } from "../support/perf/scenario";
import { streamedSearch } from "../support/scale/search";
import { test } from "../support/scale/stream";

/** How long the results are watched coming, within the ten seconds they take */
const WATCHED_MS = 8_000;

const RESULT = '[role=treegrid][aria-label="Search results"] [role=rowgroup] [role=row]';

test("a search of 250 users' 25,000 files streams in, then flings", async ({ page, stream }) => {
  await streamedSearch(page, stream);
  await visit(page, "/searches");
  await page.getByRole("combobox", { name: "Search files and users" }).fill("album");
  await scenario(page, "search stream", async (probe) => {
    await probe.drawn("first", { result: RESULT }, () => page.keyboard.press("Enter"));
    await probe.during("streaming", WATCHED_MS);
  });
  await expect(page.getByRole("main").getByRole("status").first()).toContainText(
    "25,000 files from 250 users",
    { timeout: 60_000 }
  );
  const tree = page.getByRole("treegrid", { name: "Search results" });
  await scenario(
    page,
    "search fling",
    async (probe) => void (await probe.frames("fling", () => fling(tree)))
  );
});
