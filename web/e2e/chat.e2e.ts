import { expect, test } from "@playwright/test";

import { frameText } from "../src/lib/testing/frames";
import { fakeChat, helloFrame } from "./support/fakes";
import { open, visit } from "./support/login";

test("a room reads like a chat: names, actions, links, the wall and the activity", async ({
  page
}) => {
  await fakeChat(page);
  // the daemon's own stream would list no joined rooms, and a pane keeps only the joins made
  // while it is open: the streams wait for the pane, and the first has a member join
  let paneOpen!: () => void;
  const opened = new Promise<void>((resolve) => (paneOpen = resolve));
  let joinSent = false;
  await page.route("**/api/v0/live**", async (route) => {
    const topics = (new URL(route.request().url()).searchParams.get("topics") ?? "").split(",");
    if (!topics.includes("rooms")) return route.continue();
    await opened;
    const joined = frameText(2, "rooms.user_joined", {
      roomName: "indie",
      user: { username: "guest", status: "Online", self: false }
    });
    const body = helloFrame(topics) + (joinSent ? "" : joined);
    joinSent = true;
    return route.fulfill({ headers: { "content-type": "text/event-stream" }, body });
  });
  await visit(page, "/chat/rooms/indie");
  const log = page.getByRole("log");
  await expect(log.getByText("anyone have the new boards of canada rip?")).toBeVisible();
  paneOpen();
  await expect(page.getByRole("navigation", { name: "Breadcrumb" })).toContainText("#indie");
  // bob's two lines are one group under one name, colored the same everywhere
  await expect(log.getByRole("link", { name: "bob", exact: true })).toHaveCount(1);
  const color = await log
    .getByRole("link", { name: "bob", exact: true })
    .evaluate((a) => getComputedStyle(a).color);
  const listed = page.getByRole("grid", { name: "Room members" });
  await expect(listed.getByRole("link", { name: "bob", exact: true })).toHaveCSS("color", color);
  // a /me message is an action, a slsk:// link opens the shares, a mention is marked
  await expect(log.getByText("waves at everyone")).toBeVisible();
  await expect(log.getByRole("link", { name: /^slsk:\/\/bob/ })).toHaveAttribute(
    "href",
    /#\/users\/bob\/shares\?path=Music/
  );
  await expect(log.locator('[data-message="6"]')).not.toHaveCSS(
    "background-color",
    "rgba(0, 0, 0, 0)"
  );

  await page.getByRole("tab", { name: /Wall/ }).click();
  await expect(page.getByRole("region", { name: "Room wall" })).toContainText(
    "listening to Geogaddi"
  );
  await page.getByRole("tab", { name: "Activity" }).click();
  const activity = page.getByRole("grid", { name: "Joins, leaves and status changes" });
  await expect(activity.getByRole("row").first()).toContainText(/\bjoined\b/);

  // a click on a name opens their card and keeps it open
  await log.getByRole("link", { name: "alice", exact: true }).first().click();
  await expect(page.getByRole("dialog", { name: "Profile of alice" })).toBeVisible();
  await page.mouse.move(5, 5);
  // the card closes 200 ms after the pointer leaves, so a page timer as long fires after that one
  await page.evaluate(() => new Promise((done) => setTimeout(done, 200)));
  await expect(page.getByRole("dialog", { name: "Profile of alice" })).toBeVisible();
  // the card's More opens the name's menu, which no button beside the name offers
  await page
    .getByRole("dialog", { name: "Profile of alice" })
    .getByRole("button", { name: "More" })
    .click();
  await expect(page.getByRole("menuitem", { name: "Copy username" })).toBeVisible();
  await page.keyboard.press("Escape");
});

test("a conversation's menu blocks the user, the server's notices have no such item", async ({
  page
}) => {
  await fakeChat(page);
  await visit(page, "/chat");
  await open(page, "/chat/alice");
  await page.getByRole("button", { name: "Conversation menu" }).click();
  await page.getByRole("menuitem", { name: "Block" }).click();
  await expect(page.getByRole("dialog", { name: /block/i })).toBeVisible();
  await page.keyboard.press("Escape");
  await open(page, "/chat/server");
  await page.getByRole("button", { name: "Server notices menu" }).click();
  await expect(page.getByRole("menuitem", { name: "Export as text" })).toBeVisible();
  await expect(page.getByRole("menuitem", { name: "Block" })).toHaveCount(0);
});

test("an address typed over a chat asks nothing of its name", async ({ page }) => {
  await fakeChat(page);
  const asked: string[] = [];
  page.on("request", (request) => asked.push(new URL(request.url()).pathname));
  await visit(page, "/chat");
  await page.goto("./#/chat/alice");
  await expect(page.getByRole("log")).toBeVisible();
  // as typed into the browser's bar, which the app reloads for
  await page.goto("./#/system/settings");
  await expect(page.locator('[id="soulseek.description"]')).toBeVisible();
  expect(asked.filter((path) => /conversations\/(system|settings)/.test(path))).toEqual([]);
});
