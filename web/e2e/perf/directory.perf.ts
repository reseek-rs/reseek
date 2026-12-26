import { fling } from "../support/perf/fling";
import { scenario } from "../support/perf/scenario";
import { manyUsers } from "../support/scale/directory";
import { test } from "../support/scale/stream";

const GRID = '[role=grid][aria-label="Users"]';

test("a directory of 5,000 users mounts and flings", async ({ page }) => {
  await manyUsers(page);
  await scenario(page, "directory mount", async (probe) => {
    await probe.load("mount", { rows: `${GRID} [role=rowgroup] [role=row]` }, "./#/users");
  });
  await scenario(
    page,
    "directory fling",
    async (probe) => void (await probe.frames("fling", () => fling(page.locator(GRID))))
  );
});
