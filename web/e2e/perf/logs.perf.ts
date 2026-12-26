import { fling } from "../support/perf/fling";
import { scenario } from "../support/perf/scenario";
import { busyLog } from "../support/scale/logs";
import { test } from "../support/scale/stream";

const GRID = '[role=grid][aria-label="Live log"]';

/** How long the log is watched taking records */
const WATCHED_MS = 10_000;

test("a busy live log mounts, takes fifty records a second and flings", async ({
  page,
  stream
}) => {
  await busyLog(page, stream);
  await scenario(page, "logs mount", async (probe) => {
    await probe.load("mount", { rows: `${GRID} [role=row]` }, "./#/system/logs");
  });
  await scenario(page, "logs records", (probe) => probe.during("records", WATCHED_MS));
  await scenario(
    page,
    "logs fling",
    async (probe) => void (await probe.frames("fling", () => fling(page.locator(GRID))))
  );
});
