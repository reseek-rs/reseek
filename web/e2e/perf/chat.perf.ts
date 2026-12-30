import { expect } from "@playwright/test";

import { visit } from "../support/login";
import { fling } from "../support/perf/fling";
import { scenario } from "../support/perf/scenario";
import { BUSY_ROOM, busyRoom } from "../support/scale/room";
import { test } from "../support/scale/stream";

/** How long the room is watched talking */
const WATCHED_MS = 10_000;

test("a room of 2,000 members opens, scrolls its members and talks", async ({ page, stream }) => {
  // the room keeps the page busy long after it opens, the longer the slower the CPU
  test.setTimeout(600_000);
  const { talk } = await busyRoom(page, stream);
  await visit(page, "/chat");
  const room = page
    .getByRole("grid", { name: "Rooms and conversations" })
    .getByRole("row")
    .filter({ hasText: BUSY_ROOM });
  await expect(room).toBeVisible();
  await scenario(page, "chat room open", async (probe) => {
    await probe.drawn(
      "open",
      {
        message: '[role=log][aria-label="Messages"] [data-message]',
        member: '[role=grid][aria-label="Room members"] [role=row]'
      },
      () => room.click()
    );
    await probe.quiet("open");
  });
  // before the room talks, so the fling measures the member list alone
  const members = page.getByRole("grid", { name: "Room members" });
  await scenario(
    page,
    "chat members fling",
    async (probe) => void (await probe.frames("fling", () => fling(members)))
  );
  talk();
  await scenario(page, "chat chatter", (probe) => probe.during("chatter", WATCHED_MS));
});
