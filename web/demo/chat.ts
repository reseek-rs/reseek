/** Private conversations, the server's notices, joined rooms with their talk, and the pins */

import type { Schemas } from "../src/lib/api/client.ts";
import { ago } from "./clock.ts";
import { ALBUMS, COUNTRIES, ME, remotePath, USERS } from "./names.ts";
import { bytes, type Bytes, get, json, type Route } from "./router.ts";

type PrivateMessage = Schemas["PrivateMessage"];
type RoomMessage = Schemas["RoomMessage"];

/** The name the server's notices come under */
const SERVER = "server";

/** Lines people say, a few long enough to wrap and some with links */
const SAID = [
  "hey, thanks for the share!",
  "do you happen to have the rest of that album? the folder stops at track 6",
  `slsk://${USERS[0]}/${encodeURI(remotePath(USERS[0], ALBUMS[0]))}/ has it all in flac`,
  "queued a few things, no rush",
  "that live set is incredible, the second half especially",
  "is the 24-bit version a real hi-res master or upsampled? the spectrum looks cut at 22k",
  "brb",
  "anyone around who knows a good rip of the 2010 reissue?",
  "https://example.com/reviews/longitude has a nice write-up",
  "my upload speed is terrible tonight, sorry",
  "lol",
  "ok downloading now :)",
  "the vinyl rip has way more air in the top end, worth the extra size imo, though the surface noise on side B is noticeable if you listen on headphones in a quiet room",
  "/me waves",
  `${ME}: did you get my message about the field recordings?`,
  "cheers!",
  "which one of the pressings is that?",
  "it's the 2019 first press, no remaster"
];

/** A conversation's messages, oldest first, the `n`th conversation's own mix of lines */
const privateMessages = (username: string, n: number, count: number): PrivateMessage[] =>
  Array.from({ length: count }, (_, i) => ({
    localId: n * 1000 + i + 1,
    id: n * 1000 + i + 1,
    username,
    timestamp: ago((count - i) * (7 + n) + n * 40),
    direction: (i + n) % 3 === 0 ? "out" : "in",
    message: SAID[(i * 5 + n * 3) % SAID.length],
    isAcknowledged: i < count - (n % 4),
    wasReplayed: false,
    autoReply: false
  }));

const PEERS = [0, 2, 3, 6, 9, 12, 13, 17, 22, 25, 31, 40, 47].map((i) => USERS[i]);

const MESSAGES = new Map<string, PrivateMessage[]>(
  PEERS.map((username, n) => [username, privateMessages(username, n, n === 0 ? 160 : 6 + n * 5)])
);

/** When each message with `username` was sent */
export const messageTimes = (username: string) =>
  (MESSAGES.get(username) ?? []).map((m) => m.timestamp);

const NOTICES: PrivateMessage[] = [
  "Your privileges have been extended by 30 days. Thank you for supporting Soulseek.",
  "The server will restart for maintenance in 10 minutes.",
  `User ${USERS[5]} is now a member of room lossless only`
].map((message, i) => ({
  localId: 9000 + i,
  id: 9000 + i,
  username: SERVER,
  timestamp: ago(600 - i * 200),
  direction: "in",
  message,
  isAcknowledged: true,
  wasReplayed: false,
  autoReply: false
}));

const conversation = (username: string, n: number): Schemas["Conversation"] => {
  const messages = MESSAGES.get(username) ?? [];
  const unread = messages.filter((m) => !m.isAcknowledged && m.direction === "in").length;
  return {
    username,
    isActive: true,
    isServerNotice: false,
    unAcknowledgedMessageCount: unread,
    hasUnAcknowledgedMessages: unread > 0,
    notify: n % 5 === 4 ? "none" : "all",
    draft: n === 2 ? "sure, I can send the rest tomorrow" : "",
    lastMessage: messages.at(-1) ?? null,
    messages: null
  };
};

export const conversations = () => PEERS.map(conversation);

/** What we and `username` said to each other, as the users directory counts it */
export const messageFigures = (username: string) => {
  const messages = MESSAGES.get(username) ?? [];
  const counts: Schemas["MessageCounts"] = {
    in: messages.filter((m) => m.direction === "in").length,
    out: messages.filter((m) => m.direction === "out").length,
    unread: messages.filter((m) => !m.isAcknowledged && m.direction === "in").length
  };
  return { counts, lastAt: messages.at(-1)?.timestamp ?? null };
};

export const serverConversation = (): Schemas["Conversation"] => ({
  username: SERVER,
  isActive: true,
  isServerNotice: true,
  unAcknowledgedMessageCount: 0,
  hasUnAcknowledgedMessages: false,
  notify: "all",
  draft: "",
  lastMessage: NOTICES.at(-1) ?? null,
  messages: null
});

type RoomFixture = { name: string; isPrivate: boolean; members: string[]; messages: RoomMessage[] };

const roomMessages = (roomName: string, members: string[], count: number, seed: number) =>
  Array.from({ length: count }, (_, i): RoomMessage => {
    const self = (i + seed) % 9 === 0;
    const username = self ? ME : members[(i * 7 + seed) % members.length];
    const message = SAID[(i * 3 + seed) % SAID.length];
    return {
      localId: i + 1,
      roomName,
      username,
      message,
      timestamp: ago((count - i) * 2.5),
      self,
      isMention: !self && message.includes(ME),
      hidden: false
    };
  });

const room = (
  name: string,
  isPrivate: boolean,
  size: number,
  count: number,
  seed: number
): RoomFixture => {
  const members = Array.from(
    { length: size },
    (_, i) => USERS[(i * 13 + seed) % USERS.length]
  ).filter((u, i, all) => all.indexOf(u) === i);
  return { name, isPrivate, members, messages: roomMessages(name, members, count, seed) };
};

const ROOMS: RoomFixture[] = [
  room("field recordings", false, 60, 220, 1),
  room("post-rock", false, 45, 140, 4),
  room("lossless only", true, 14, 60, 7)
];

/** Rooms we left whose history is still kept */
const STORED = [room("ambient & drone", false, 30, 80, 11), room("jazz cellar", false, 25, 50, 13)];

const unreadOf = (r: RoomFixture, i: number) => ({
  unread: i === 0 ? 12 : i === 2 ? 3 : 0,
  mentions: r.messages.filter((m) => m.isMention).slice(-2).length
});

export const joinedRooms = (): Schemas["JoinedRoom"][] =>
  ROOMS.map((r, i) => ({
    name: r.name,
    userCount: r.members.length + 1,
    notify: i === 1 ? "all" : "mentions",
    lastMessage: r.messages.at(-1) ?? null,
    lastMessageAt: r.messages.at(-1)?.timestamp ?? null,
    lastReadId: r.messages.length - unreadOf(r, i).unread,
    refused: false,
    ...unreadOf(r, i)
  }));

const roomDetail = (r: RoomFixture): Schemas["Room"] => ({
  name: r.name,
  isPrivate: r.isPrivate,
  owner: r.isPrivate ? ME : null,
  operators: r.isPrivate ? [r.members[0], r.members[1]] : null,
  operatorCount: r.isPrivate ? 2 : null,
  members: r.isPrivate ? r.members : null,
  messages: null,
  tickers: r.members.slice(0, 6).map((username, i) => ({
    username,
    ticker: [
      "listening to the shipping forecast",
      `sharing all of ${ALBUMS[i].artist}`,
      "back at 9",
      "ask before queueing more than 2 albums please",
      "new rips up: vinyl, 24/96",
      "☕"
    ][i],
    hidden: false
  })),
  users: [
    ...r.members.map((username, i) => ({
      username,
      status: i % 6 === 5 ? ("away" as const) : ("online" as const),
      averageSpeed: 150_000 + ((i * 711_013) % 9_000_000),
      uploadCount: (i * 37) % 900,
      fileCount: (i * 4_219) % 60_000,
      directoryCount: (i * 311) % 5_000,
      countryCode: COUNTRIES[i % COUNTRIES.length],
      slotsFull: i % 8 === 3,
      self: false
    })),
    {
      username: ME,
      status: "online",
      averageSpeed: 2_412_000,
      uploadCount: 3_917,
      fileCount: 18_406,
      directoryCount: 1_284,
      countryCode: "NL",
      slotsFull: false,
      self: true
    }
  ]
});

const findRoom = (name: string) => [...ROOMS, ...STORED].find((r) => r.name === name) ?? ROOMS[0];

/** A page of `messages`, sorted by local id, before or after the ids the query names */
const page = <M extends { localId: number }>(messages: M[], query: URLSearchParams) => {
  const limit = Number(query.get("limit") ?? 100);
  const before = query.get("beforeLocalId");
  const after = query.get("afterLocalId");
  if (after) {
    const past = messages.filter((m) => m.localId > Number(after));
    return { messages: past.slice(0, limit), hasMore: past.length > limit };
  }
  const until = before ? messages.filter((m) => m.localId < Number(before)) : messages;
  return { messages: until.slice(-limit), hasMore: until.length > limit };
};

const history = (r: RoomFixture, query: URLSearchParams): Schemas["RoomHistory"] => {
  return {
    ...page(r.messages, query),
    gaps:
      r.name === "post-rock"
        ? [{ from: ago(60 * 30), to: ago(60 * 29), reason: "disconnected" }]
        : []
  };
};

export const pins = (): Schemas["ChatPins"] => ({
  revision: 3,
  pins: [
    { kind: "room", name: "field recordings" },
    { kind: "user", name: PEERS[0] }
  ]
});

export const unread = (): Schemas["ChatUnread"] => {
  const byUser = Object.fromEntries(
    conversations()
      .filter((c) => c.unAcknowledgedMessageCount > 0)
      .map((c) => [c.username, c.unAcknowledgedMessageCount])
  );
  const rooms = Object.fromEntries(ROOMS.map((r, i) => [r.name, unreadOf(r, i)]));
  const mentions = Object.values(rooms).reduce((a, r) => a + r.mentions, 0);
  // the badge counts unread private messages and room mentions, not every room line
  return {
    conversations: byUser,
    rooms,
    total: Object.values(byUser).reduce((a, b) => a + b, 0) + mentions,
    totalMentions: mentions
  };
};

const AVAILABLE = [
  ...ROOMS.map((r) => r.name),
  ...STORED.map((r) => r.name),
  "indie",
  "electronic",
  "classical",
  "hip-hop beats",
  "metal",
  "vinyl rippers",
  "soundtracks",
  "world music",
  "80s synth",
  "free improvisation",
  "bluegrass",
  "chiptune",
  "shoegaze",
  "krautrock",
  "bossa nova",
  "city pop",
  "noise",
  "lo-fi tape",
  "dub",
  "folk song archive"
];

/** The `n`th message of the public room feed, said in one of the rooms anyone can join */
export const publicMessage = (n: number): Schemas["PublicRoomMessage"] => ({
  roomName: AVAILABLE[(n * 7) % AVAILABLE.length],
  username: USERS[(n * 11) % USERS.length],
  message: SAID[(n * 5) % SAID.length],
  receivedAt: new Date().toISOString()
});

const search = (query: URLSearchParams): Schemas["Page_MessageHit"] => {
  const q = (query.get("q") ?? "").toLowerCase();
  const fromRooms = [...ROOMS, ...STORED].flatMap((r) =>
    r.messages.map((m): Schemas["MessageHit"] => ({
      kind: "room",
      room: r.name,
      localId: m.localId,
      username: m.username,
      timestamp: m.timestamp,
      message: m.message,
      snippet: m.message
    }))
  );
  const fromPeople = [...MESSAGES.values()].flat().map((m): Schemas["MessageHit"] => ({
    kind: "private",
    room: null,
    localId: m.localId,
    username: m.username,
    timestamp: m.timestamp,
    message: m.message,
    snippet: m.message
  }));
  const hits = [...fromRooms, ...fromPeople].filter((h) => h.message.toLowerCase().includes(q));
  const offset = Number(query.get("offset") ?? 0);
  return {
    items: hits.slice(offset, offset + Number(query.get("limit") ?? 50)),
    total: hits.length
  };
};

/** One line of a text export: the time to the second, who, and the message indented under it */
const exportLine = (at: string, author: string, text: string) =>
  `${at.replace(/\.\d+Z$/, "Z")} ${author}: ${text.replaceAll("\n", "\n  ")}\n`;

/** A conversation or a room's history as the file it saves as, JSON or text */
const exported =
  (lines: { timestamp: string; author: string; message: string }[], whole: unknown) =>
  (query: URLSearchParams): Bytes =>
    query.get("format") === "text"
      ? {
          type: "text/plain; charset=utf-8",
          body: new TextEncoder().encode(
            lines.map((l) => exportLine(l.timestamp, l.author, l.message)).join("")
          )
        }
      : { type: "application/json", body: new TextEncoder().encode(JSON.stringify(whole)) };

/** The header that saves an export as `<kind>-<name>-<date>.<extension>` */
const saveAs = (kind: string, name: string, query: URLSearchParams) => ({
  "Content-Disposition": `attachment; filename="${kind}-${name.replaceAll(/[^\w.-]/g, "_")}-${new Date().toISOString().slice(0, 10)}.${query.get("format") === "text" ? "txt" : "json"}"`
});

const conversationExport = (username: string) => {
  const messages = username === SERVER ? NOTICES : (MESSAGES.get(username) ?? []);
  return exported(
    messages.map((m) => ({ ...m, author: m.direction === "in" ? m.username : ME })),
    messages
  );
};

const roomExport = (name: string) => {
  const { messages } = findRoom(name);
  return exported(
    messages.map((m) => ({ ...m, author: m.username })),
    messages
  );
};

export const chatRoutes: Route[] = [
  bytes(
    "get",
    "/api/v0/conversations/{username}/export",
    ({ path, query }) => conversationExport(path.username)(query),
    ({ path, query }) => saveAs("chat", path.username, query)
  ),
  bytes(
    "get",
    "/api/v0/rooms/history/{roomName}/export",
    ({ path, query }) => roomExport(path.roomName)(query),
    ({ path, query }) => saveAs("room", path.roomName, query)
  ),
  get("/api/v0/conversations", () => conversations()),
  get("/api/v0/conversations/{username}", ({ path }) => {
    if (path.username === SERVER) return serverConversation();
    return conversation(path.username, Math.max(0, PEERS.indexOf(path.username)));
  }),
  get("/api/v0/conversations/{username}/messages", ({ path, query }) =>
    page(path.username === SERVER ? NOTICES : (MESSAGES.get(path.username) ?? []), query)
  ),
  get("/api/v0/rooms/joined", joinedRooms),
  json("post", "/api/v0/rooms/joined", ({ body }) =>
    roomDetail(room(body.name, !!body.private, 20, 0, 3))
  ),
  get("/api/v0/rooms/joined/{roomName}", ({ path }) => roomDetail(findRoom(path.roomName))),
  get("/api/v0/rooms/joined/{roomName}/messages", ({ path, query }) =>
    history(findRoom(path.roomName), query)
  ),
  get("/api/v0/rooms/history", () => ({
    rooms: [...ROOMS, ...STORED].map((r, i) => ({
      name: r.name,
      joined: i < ROOMS.length,
      messageCount: r.messages.length,
      firstAt: r.messages[0].timestamp,
      lastAt: r.messages.at(-1)?.timestamp ?? r.messages[0].timestamp
    }))
  })),
  get("/api/v0/rooms/history/{roomName}/messages", ({ path, query }) =>
    history(findRoom(path.roomName), query)
  ),
  get("/api/v0/rooms/available", () =>
    AVAILABLE.map((name, i) => ({
      name,
      userCount: 3 + ((i * 173) % 900),
      joined: ROOMS.some((r) => r.name === name),
      isPrivate: name === "lossless only",
      isOwned: name === "lossless only",
      isModerated: i % 9 === 4
    }))
  ),
  get("/api/v0/chat/pins", pins),
  json("put", "/api/v0/chat/pins", ({ body }) => ({ revision: pins().revision + 1, pins: body })),
  get("/api/v0/messages/search", ({ query }) => search(query))
];
