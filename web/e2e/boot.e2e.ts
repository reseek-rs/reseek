import { expect, test } from "@playwright/test";

import { recordRequests, repeats } from "./support/perf/network";

/** How many event streams a cold load opens: the first screen's topics are added to the one open */
const STREAMS = 1;

/**
 * The reads of the API a cold load makes more than once. The server's notices are read as chat
 * starts and again when the conversations' snapshot comes, which leaves them out
 */
const REPEATED = ["conversations/server?username=server&includeMessages=false"];

/**
 * The most bytes a cold load may bring over the wire, a tenth over what it brings, nearly all of
 * it the UI's code
 */
const WIRE_BYTES = 828_000;

/** How long no new request has to come for the load to be over, past the wait of a topic change */
const QUIET_MS = 1_500;

test("a cold load opens one stream, repeats one read and stays in its bytes", async ({ page }) => {
  const recording = await recordRequests(await page.context().newCDPSession(page));
  await page.goto("./");
  await expect(page.getByRole("region", { name: "Current activity" })).toBeVisible();
  for (let seen = -1; seen !== recording.made().length;) {
    seen = recording.made().length;
    await page.waitForTimeout(QUIET_MS);
  }
  const requests = recording.made();
  const api = (url: string) => url.replace(/^.*\/api\/v0\//, "");

  const streams = requests.map((r) => api(r.url)).filter((url) => url.startsWith("live?"));
  expect(streams).toHaveLength(STREAMS);

  const reads = requests.filter((r) => r.method === "GET" && r.url.includes("/api/v0/"));
  expect(
    repeats(reads)
      .map((r) => api(r.request))
      .toSorted()
  ).toEqual(REPEATED);

  const bytes = requests.reduce((sum, r) => sum + r.bytes, 0);
  expect(bytes, "the load outgrew its budget").toBeLessThan(WIRE_BYTES);
  expect(bytes, "the load shrank: lower WIRE_BYTES to hold it there").toBeGreaterThan(
    WIRE_BYTES * 0.8
  );
});
