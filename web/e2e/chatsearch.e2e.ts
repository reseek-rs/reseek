import { expect, type Page } from "@playwright/test";

import { fakeChat } from "./support/fakes";
import { open, visit } from "./support/login";
import { type FakeStream, test } from "./support/scale/stream";

const box = (page: Page) => page.getByRole("combobox", { name: "Search chats" });
const options = (page: Page) => page.getByRole("option");
const results = (page: Page) => page.getByRole("region", { name: "Search results" });
const part = (page: Page, name: string) => results(page).getByRole("grid", { name });

const at = (id: number) => new Date(Date.UTC(2026, 9, 27, 12, 0, id)).toISOString();

/** Message `id` of the long room "jazz", the same on every page */
const jazz = (id: number) => ({
  localId: id,
  sentAt: at(id),
  username: id % 2 ? "bob" : "carol",
  message: id === 150 ? "floyd came up here" : `line ${id}`,
  roomName: "jazz",
  self: false,
  isMention: false,
  hidden: false
});

const HITS = [
  {
    kind: "room",
    roomName: "jazz",
    username: "carol",
    sentAt: at(150),
    message: "floyd came up here",
    localId: 150,
    snippet: "<mark>floyd</mark> came up here"
  },
  {
    kind: "private",
    roomName: null,
    username: "alice",
    sentAt: at(1),
    message: "have you heard floyd?",
    localId: 2,
    snippet: "have you heard <mark>floyd</mark>?"
  }
];

/**
 * Adds to `fakeChat`: a long room "jazz" known from the server's list, read a page at a time, a
 * user in the directory, and a search whose messages hold "floyd"
 */
const fakeSearch = async (page: Page, stream: FakeStream) => {
  await fakeChat(page, stream);
  await page.route("**/api/v0/rooms/available", (route) =>
    route.fulfill({
      json: [
        { name: "jazz", userCount: 12, isPrivate: false, isOwned: false, isModerated: false },
        { name: "floydians", userCount: 3, isPrivate: false, isOwned: false, isModerated: false }
      ].map((r) => ({ ...r, joined: false }))
    })
  );
  await page.route("**/api/v0/rooms/history", (route) => route.fulfill({ json: { rooms: [] } }));
  await page.route("**/api/v0/rooms/history/jazz/messages**", (route) => {
    const url = new URL(route.request().url());
    const limit = Number(url.searchParams.get("limit"));
    const ids = Array.from({ length: 450 }, (_, n) => n + 1);
    const after = url.searchParams.get("afterLocalId");
    const past = ids.filter((id) => id > Number(after));
    const up = ids.filter((id) => id < Number(url.searchParams.get("beforeLocalId") ?? 451));
    const page = after === null ? up.slice(-limit) : past.slice(0, limit);
    const more = (after === null ? up : past).length > limit;
    return route.fulfill({ json: { messages: page.map(jazz), hasMore: more, gaps: [] } });
  });
  await page.route("**/api/v0/rooms/joined/jazz**", (route) =>
    route.fulfill({ status: 404, json: { error: "Not in the room" } })
  );
  await page.route("**/api/v0/users?**", (route) => {
    const q = new URL(route.request().url()).searchParams.get("q") ?? "";
    const users = "floyd_fan".includes(q)
      ? [
          {
            username: "floyd_fan",
            presence: "online",
            groups: [],
            uploads: {
              queueGroup: "default",
              slots: 10,
              speedLimitGroup: "default",
              speedLimit: null,
              limits: []
            }
          }
        ]
      : [];
    return route.fulfill({ json: { items: users, total: users.length } });
  });
  await page.route("**/api/v0/messages?**", (route) => {
    const asked = new URL(route.request().url()).searchParams;
    const wanted = asked.get("kind") === "rooms" ? "room" : asked.get("kind");
    const hits = HITS.filter(
      (h) => asked.get("q")?.includes("flo") && (wanted === "all" || wanted === h.kind)
    );
    // "line" finds a message of jazz's on each of 120, a page at a time
    if (asked.get("q")?.includes("line")) {
      const offset = Number(asked.get("offset"));
      const lines = Array.from({ length: 120 }, (_, n) => ({
        kind: "room",
        roomName: "jazz",
        username: "bob",
        sentAt: at(n + 1),
        message: `line ${n + 1}`,
        localId: n + 1,
        snippet: `<mark>line</mark> ${n + 1}`
      }));
      const limit = Number(asked.get("limit"));
      return route.fulfill({ json: { items: lines.slice(offset, offset + limit), total: 120 } });
    }
    return route.fulfill({ json: { items: hits, total: hits.length } });
  });
};

test("typing lists rooms, users and messages in categories, walked by the arrows", async ({
  page,
  stream
}) => {
  await fakeSearch(page, stream);
  await visit(page, "/chat");
  await box(page).fill("floyd");
  const list = page.getByRole("listbox");
  await expect(list).toContainText("Rooms");
  await expect(list).toContainText("Users");
  await expect(list).toContainText("Messages");
  await expect(options(page)).toHaveText([
    /All results for "floyd"/,
    /floydians.*3 users/,
    /floyd_fan.*Online/,
    /#jazz, carol.*floyd came up here/,
    /alice.*have you heard floyd\?/
  ]);
  // what matched is marked, in names and in messages
  await expect(list.locator("mark").first()).toHaveText("floyd");
  // an option a click picks holds no link
  await expect(options(page).getByRole("link")).toHaveCount(0);

  // the arrows reach every entry, and Escape closes the list with the text kept
  await page.keyboard.press("ArrowDown");
  await page.keyboard.press("ArrowDown");
  await expect(options(page).nth(2)).toHaveAttribute("data-highlighted", "");
  await page.keyboard.press("Escape");
  await expect(options(page)).toHaveCount(0);
  await expect(box(page)).toHaveValue("floyd");
  await page.keyboard.press("ArrowDown");
  await expect(options(page)).toHaveCount(5);
  await page.keyboard.press("ArrowDown");
  await page.keyboard.press("Enter");
  await expect(page).toHaveURL(/#\/chat\/rooms\/floydians$/);
});

test("an exact name opens its chat from the box, by Enter or a click", async ({ page, stream }) => {
  await fakeSearch(page, stream);
  await visit(page, "/chat");
  await box(page).fill("indie");
  await expect(options(page).first()).toContainText("indie");
  await page.keyboard.press("Enter");
  await expect(page).toHaveURL(/#\/chat\/rooms\/indie$/);
  await expect(box(page)).toHaveValue("");

  // a name known only to the directory is waited for, however fast the Enter comes
  await box(page).fill("floyd_fan");
  await page.keyboard.press("Enter");
  await expect(page).toHaveURL(/#\/chat\/floyd_fan$/);

  await box(page).fill("alice");
  await options(page).first().click();
  await expect(page).toHaveURL(/#\/chat\/alice$/);
});

test("Enter opens the results, walked by key, and Back and Escape return from a message", async ({
  page,
  stream
}) => {
  await fakeSearch(page, stream);
  await visit(page, "/chat");
  await box(page).fill("floyd");
  await page.keyboard.press("Enter");
  await expect(page).toHaveURL(/#\/chat\/search\?q=floyd$/);

  // categorized, the messages under their chat, with the keys on the first part
  const lines = results(page);
  await expect(part(page, "Rooms")).toBeFocused();
  await expect(lines.getByRole("heading")).toContainText(["Rooms", "Users", "Messages"]);
  await expect(lines.locator('[data-line="chat:room:jazz"]')).toContainText("jazz");
  await expect(lines.locator("mark").first()).toHaveText("floyd");
  await expect(box(page)).toHaveValue("floyd");

  // the keys walk the messages and Enter opens one; Escape comes back to its line
  await part(page, "Messages").focus();
  await page.keyboard.press("End");
  await page.keyboard.press("ArrowUp");
  await page.keyboard.press("Enter");
  await expect(page).toHaveURL(/#\/chat\/rooms\/jazz\?at=150&q=floyd$/);
  await expect(page.getByRole("log").locator('[data-message="150"]')).toBeVisible();
  await page.keyboard.press("Escape");
  await expect(part(page, "Messages")).toBeFocused();
  await page.keyboard.press("Enter");
  await expect(page).toHaveURL(/#\/chat\/rooms\/jazz\?at=150&q=floyd$/);
  await page.keyboard.press("Escape");
  await expect(page).toHaveURL(/#\/chat\/search\?q=floyd$/);

  await page.reload();
  await expect(results(page).getByRole("row").filter({ hasText: "came up here" })).toBeVisible();
  await expect(box(page)).toHaveValue("floyd");

  const hit = results(page).getByRole("row").filter({ hasText: "came up here" });
  await hit.click();
  await expect(page).toHaveURL(/#\/chat\/rooms\/jazz\?at=150&q=floyd$/);

  // the real conversation, around the message, highlighted, with the chat's own composer
  const log = page.getByRole("log");
  const found = log.locator('[data-message="150"]');
  await expect(found).toBeVisible();
  // the ring drawn around it
  await expect(found).not.toHaveCSS("box-shadow", "none");
  await expect(log.locator('[data-message="151"]')).toBeVisible();
  await expect(page.getByRole("textbox", { name: "Message" })).toBeVisible();
  await found.hover();
  await expect(found.getByRole("button", { name: "Copy text" })).toBeVisible();

  // older and newer pages come as the list scrolls
  await log.evaluate((b) => (b.scrollTop = b.scrollHeight));
  await expect(log.locator('[data-message="251"]')).toBeAttached();
  // the page read on the way down stays below the view, two frames on as well
  await log.evaluate(
    () => new Promise((done) => requestAnimationFrame(() => requestAnimationFrame(done)))
  );
  await expect(log.locator('[data-message="250"]')).toBeInViewport();
  await log.evaluate((b) => (b.scrollTop = 0));
  await expect(log.locator('[data-message="50"]')).toBeAttached();
  await expect(page.getByRole("button", { name: "Jump to latest" })).toBeVisible();

  await page.goBack();
  await expect(page).toHaveURL(/#\/chat\/search\?q=floyd$/);
  await expect(results(page)).toBeVisible();

  await results(page).getByRole("row").filter({ hasText: "came up here" }).click();
  await expect(log.locator('[data-message="150"]')).toBeVisible();
  await page.keyboard.press("Escape");
  await expect(page).toHaveURL(/#\/chat\/search\?q=floyd$/);
  await expect(box(page)).toHaveValue("floyd");
  await expect(results(page)).toBeVisible();

  // the same way back from the bar over the chat
  await results(page).getByRole("row").filter({ hasText: "have you heard" }).click();
  await expect(page).toHaveURL(/#\/chat\/alice\?at=2&q=floyd$/);
  await page.getByRole("button", { name: 'Back to results for "floyd"' }).click();
  await expect(results(page)).toBeVisible();
});

test("the messages can be narrowed, and the address keeps it", async ({ page, stream }) => {
  await fakeSearch(page, stream);
  await visit(page, "/chat");
  await open(page, "/chat/search?q=floyd");
  await expect(results(page)).toContainText("have you heard");
  await page.getByRole("combobox", { name: "Which messages" }).click();
  await page.getByRole("option", { name: "Room messages" }).click();
  await expect(page).toHaveURL(/#\/chat\/search\?q=floyd&in=rooms$/);
  await expect(results(page)).not.toContainText("have you heard");

  await results(page).getByRole("row").filter({ hasText: "came up here" }).click();
  await expect(page).toHaveURL(/#\/chat\/rooms\/jazz\?at=150&q=floyd&in=rooms$/);
  await page.keyboard.press("Escape");
  await expect(page).toHaveURL(/#\/chat\/search\?q=floyd&in=rooms$/);
  await page.reload();
  await expect(results(page)).toContainText("came up here");
  await expect(results(page)).not.toContainText("have you heard");

  // Enter on the same text keeps the filter and takes no step in the history
  const steps = await page.evaluate(() => history.length);
  await box(page).fill("floyd");
  await page.keyboard.press("Enter");
  await expect(page).toHaveURL(/#\/chat\/search\?q=floyd&in=rooms$/);
  await expect(results(page)).not.toContainText("have you heard");
  expect(await page.evaluate(() => history.length)).toBe(steps);
});

test("the messages come a page at a time, and the way back from one lands on its page", async ({
  page,
  stream
}) => {
  await fakeSearch(page, stream);
  await visit(page, "/chat");
  await open(page, "/chat/search?q=line");
  await expect(part(page, "Messages")).toContainText("line 50");
  await expect(page.getByText("1–50 of 120 matches")).toBeVisible();
  await page.getByRole("button", { name: "Page 2" }).click();
  await expect(page).toHaveURL(/#\/chat\/search\?q=line&page=2$/);
  await expect(part(page, "Messages")).toContainText("line 51");

  await part(page, "Messages").getByRole("row").filter({ hasText: "line 60" }).click();
  await expect(page).toHaveURL(/#\/chat\/rooms\/jazz\?at=60&q=line&page=2$/);
  await page.keyboard.press("Escape");
  await expect(page).toHaveURL(/#\/chat\/search\?q=line&page=2$/);
  await expect(part(page, "Messages")).toBeFocused();
  await expect(page.getByText("51–100 of 120 matches")).toBeVisible();
});

test("Jump to latest leaves the older messages for the newest", async ({ page, stream }) => {
  await fakeSearch(page, stream);
  await visit(page, "/chat");
  await open(page, "/chat/rooms/jazz?at=150&q=floyd");
  const log = page.getByRole("log");
  await expect(log.locator('[data-message="150"]')).toBeVisible();
  await page.getByRole("button", { name: "Jump to latest" }).click();
  await expect(log.locator('[data-message="450"]')).toBeVisible();
  await expect(log.locator('[data-message="150"]')).toHaveCount(0);
  await expect(page.getByRole("button", { name: "Jump to latest" })).toHaveCount(0);
});

test("a search that finds nothing says so, and offers the name", async ({ page, stream }) => {
  await fakeSearch(page, stream);
  await visit(page, "/chat");
  await box(page).fill("zzz");
  await expect(page.getByRole("listbox")).toContainText("No rooms, users or messages match");
  await page.keyboard.press("Enter");
  await expect(page.getByText('Nothing matches "zzz"')).toBeVisible();
  await page.getByRole("button", { name: "Join zzz" }).click();
  await expect(page.getByRole("dialog")).toBeVisible();
});
