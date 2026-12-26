import type { Page } from "@playwright/test";

import type { Schemas } from "../../../src/lib/api/client";
import { joinedRoom, roomMessage } from "../fakes.ts";
import { between, pick, seeded, username } from "./random.ts";
import type { FakeStream } from "./stream.ts";

/** The room `busyRoom` answers for */
export const BUSY_ROOM = "indie";

const MEMBERS = 2_000;
const HISTORY = 2_000;
/** How often someone says something */
const SAID_EVERY_MS = 100;

const LINES = [
  "anyone have the new one in flac?",
  "yes, it is in my shares under Music",
  "thanks, grabbing it now",
  "that pressing is the one with the longer take on side two, the reissue cut it down to four minutes",
  "lol",
  "queue is long today, sorry all",
  "did you see https://example.com/review ?"
] as const;

const COUNTRIES = ["NL", "DE", "US", "FR", "JP", "BR"] as const;

/** When the `n`th message of the room was said, one every three seconds */
const saidAt = (n: number) => new Date(Date.UTC(2026, 9, 27, 12, 0, n * 3)).toISOString();

/**
 * Answers the chat calls with one joined room of 2,000 members and 2,000 stored messages, read a
 * page at a time as the daemon gives them. Gives what starts its members saying ten things a
 * second on the stream, so a scenario can tell the room opening from the room talking
 */
export const busyRoom = async (page: Page, stream: FakeStream) => {
  const random = seeded(3);
  const said = (n: number) =>
    roomMessage(
      n,
      saidAt(n),
      username(between(random, 0, MEMBERS - 1)),
      pick(random, LINES),
      BUSY_ROOM
    );
  const messages = Array.from({ length: HISTORY }, (_, n) => said(n + 1));
  const users = Array.from({ length: MEMBERS }, (_, n) => ({
    username: username(n),
    status: n % 3 === 2 ? ("Away" as const) : ("Online" as const),
    averageSpeed: between(random, 10_000, 9_000_000),
    uploadCount: between(random, 0, 5_000),
    fileCount: between(random, 0, 90_000),
    directoryCount: between(random, 0, 4_000),
    countryCode: pick(random, COUNTRIES),
    slotsFull: random() < 0.2,
    self: false
  }));
  const joined = () => [
    joinedRoom(BUSY_ROOM, {
      userCount: MEMBERS,
      lastMessageAt: messages.at(-1)?.timestamp ?? null,
      lastMessage: messages.at(-1) ?? null,
      lastReadId: messages.length
    })
  ];
  stream.snapshot("rooms", () => [{ type: "rooms.list", data: joined() }]);

  /** A page of the stored messages, the newest unless the request says where to read from */
  const history = (query: URLSearchParams): Schemas["RoomHistory"] => {
    const limit = Number(query.get("limit") ?? 100);
    const before = query.get("before");
    const after = query.get("after");
    if (after !== null) {
      const newer = messages.filter((m) => m.localId > Number(after));
      return { messages: newer.slice(0, limit), hasMore: newer.length > limit, gaps: [] };
    }
    const older = before === null ? messages : messages.filter((m) => m.localId < Number(before));
    return { messages: older.slice(-limit), hasMore: older.length > limit, gaps: [] };
  };
  await page.route("**/api/v0/rooms/joined", (route) => route.fulfill({ json: joined() }));
  await page.route(`**/api/v0/rooms/joined/${BUSY_ROOM}**`, (route) => {
    const url = new URL(route.request().url());
    if (route.request().method() !== "GET") return route.fulfill({ status: 204 });
    if (url.pathname.endsWith("/messages")) {
      return route.fulfill({ json: history(url.searchParams) });
    }
    return route.fulfill({
      json: {
        name: BUSY_ROOM,
        isPrivate: false,
        users,
        tickers: [],
        messages: null
      } satisfies Schemas["Room"]
    });
  });
  return {
    talk: () =>
      stream.every(SAID_EVERY_MS, () => {
        const message = said(messages.length + 1);
        messages.push(message);
        stream.send("rooms", [{ type: "rooms.message", data: { roomName: BUSY_ROOM, message } }]);
      })
  };
};
