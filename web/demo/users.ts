/**
 * The users directory, each user's profile, shares, picture and interests, the groups they are
 * in and who is blocked
 */

import type { Schemas } from "../src/lib/api/client.ts";
import { valueAt } from "../src/lib/config/values.ts";
import { BLOCK_RULES, options } from "./application.ts";
import { messageFigures, messageTimes } from "./chat.ts";
import { ago } from "./clock.ts";
import { blockEvents } from "./logs.ts";
import {
  address,
  ALBUMS,
  albumFolder,
  COUNTRIES,
  shareRoot,
  trackFile,
  trackSize,
  USERS
} from "./names.ts";
import { bytes, empty, get, json, type Route } from "./router.ts";
import { file } from "./searches.ts";
import { downloads, isEnded, isWaiting, uploads } from "./transfers.ts";

type Summary = Schemas["UserSummary"];
type Transfer = Schemas["Transfer"];

/** The users put in each group by hand, by the group's name, as writes leave them */
const byHand = new Map([
  ["friends", new Set([USERS[0], USERS[2], USERS[3], USERS[12]])],
  ["jazz_heads", new Set([USERS[10], USERS[24], USERS[47], USERS[54]])],
  ["slow_peers", new Set([USERS[4], USERS[33]])]
]);

/** Puts `username` in the group `name` by hand */
const putIn = (name: string, username: string) => {
  const held = byHand.get(name) ?? new Set<string>();
  byHand.set(name, held.add(username));
};

/** Takes everyone put in the group `name` by hand out of it */
const letGo = (name: string) => {
  const held = [...(byHand.get(name) ?? [])];
  byHand.delete(name);
  return held;
};

/** A group as the options hold it, one just made with none of its settings */
type Configured = {
  color?: string;
  buddies?: boolean;
  privileged?: boolean;
  shares_fewer_than?: { files?: number | null; directories?: number | null };
  countries?: string[];
  upload?: { slots?: number | null; speed_limit?: number | null; strategy?: string | null };
  blocked_from?: Schemas["BlockScope"][];
};

const DEFAULT = "default";

const option = (key: string) => valueAt(options().values, key);
const configured = () => option("transfers.groups") as Record<string, Configured>;

/** The groups of the options but everyone's, highest first, those the order leaves out last */
const ordered = (): [string, Configured][] => {
  const groups = configured();
  const names = [
    ...(option("transfers.group_order") as string[]),
    ...Object.keys(groups).toSorted()
  ];
  return [...new Set(names)]
    .filter((name) => name !== DEFAULT && Object.hasOwn(groups, name))
    .map((name) => [name, groups[name]]);
};

/** The names of those groups, highest first */
export const groupNames = () => ordered().map(([name]) => name);

/** Whether anything in `settings` is set */
const setsAny = (settings: unknown): boolean =>
  typeof settings === "object" && settings !== null
    ? Object.values(settings).some(setsAny)
    : settings !== null && settings !== undefined;

/** The group `name` as the API shows it, `group` its options when they still have it */
const shown = (
  name: string,
  group: Configured | undefined,
  rules: Schemas["GroupRule"][]
): Schemas["UserGroup"] => ({
  name,
  rules,
  defined: !!group,
  uploadSettings: setsAny(group?.upload),
  color: group && name !== DEFAULT ? (group.color ?? "blue") : null,
  blockedFrom: group?.blocked_from ?? []
});

/** The rules `group` has */
const rulesOf = (group: Configured): Schemas["GroupRule"][] => [
  ...(group.buddies ? ["buddies" as const] : []),
  ...(group.privileged ? ["privileged" as const] : []),
  ...(setsAny(group.shares_fewer_than) ? ["sharesFewerThan" as const] : []),
  ...(group.countries?.length ? ["countries" as const] : [])
];

const BUDDIES = [USERS[0], USERS[2], USERS[3], USERS[6], USERS[12], USERS[24], USERS[40]];
const BLOCKED = [USERS[57], USERS[58]];
const PRESENCE: Schemas["UserPresence"][] = ["online", "online", "away", "offline"];

/** What we moved with the `n`th user before the transfers listed now, which a cleanup took away */
const earlier = (n: number) => ({ succeeded: (n * 37) % 120, failed: (n * 7) % 9 });

const counts = (
  list: Transfer[],
  before = { succeeded: 0, failed: 0 }
): Schemas["TransferCounts"] => ({
  succeeded: before.succeeded + list.filter((t) => t.state === "succeeded").length,
  failed: before.failed + list.filter((t) => isEnded(t.state) && t.state !== "succeeded").length,
  active: list.filter((t) => t.state === "inProgress" || t.state === "initializing").length,
  queued: list.filter((t) => isWaiting(t.state)).length
});

const withBytes = (
  list: Transfer[],
  before: ReturnType<typeof earlier>
): Schemas["TransferFigures"] => ({
  ...counts(list, before),
  bytes: list.reduce((a, t) => a + t.bytesTransferred, 0) + before.succeeded * 31_000_000
});

const block = (username: string, i: number): Schemas["Block"] => ({
  username,
  addresses: i === 0 ? [address(77)] : [],
  reason: i === 0 ? "queued 4,000 files in a minute" : "abusive messages",
  scopes:
    i === 0 ? ["uploads", "messages"] : ["uploads", "searches", "browse", "messages", "rooms"],
  source: "api",
  createdAt: ago(60 * 24 * (3 + i)),
  createdBy: "local:reseek",
  expiresAt: null
});

/** What decides the groups of the `n`th user besides who is put in them by hand */
const facts = (username: string, n: number) => ({
  buddy: BUDDIES.includes(username),
  isPrivileged: n % 5 === 1,
  countryCode: n % 9 === 8 ? null : COUNTRIES[n % COUNTRIES.length],
  fileCount: 400 + ((n * 7_919) % 90_000),
  directoryCount: 30 + ((n * 467) % 6_000)
});

/** The groups `username`, the `n`th user, is in, highest first, then those the options lost */
const groupsOf = (username: string, n: number): Schemas["UserGroup"][] => {
  const user = facts(username, n);
  const held = ordered().flatMap(([name, group]) => {
    const { files, directories } = group.shares_fewer_than ?? {};
    const rules: Schemas["GroupRule"][] = [
      ...(byHand.get(name)?.has(username) ? ["manual" as const] : []),
      ...(group.buddies && user.buddy ? ["buddies" as const] : []),
      ...(group.privileged && user.isPrivileged ? ["privileged" as const] : []),
      ...(user.fileCount < (files ?? 0) || user.directoryCount < (directories ?? 0)
        ? ["sharesFewerThan" as const]
        : []),
      ...(user.countryCode && group.countries?.includes(user.countryCode)
        ? ["countries" as const]
        : [])
    ];
    return rules.length ? [shown(name, group, rules)] : [];
  });
  const gone = [...byHand].filter(
    ([name, users]) => !(name in configured()) && users.has(username)
  );
  return [...held, ...gone.map(([name]) => shown(name, undefined, ["manual"]))];
};

/** What the uploads of a user in `groups` get, each setting from the highest group to set it */
const uploadsFrom = (groups: Schemas["UserGroup"][]): Schemas["UserUploads"] => {
  const uploadOf = (name: string) => configured()[name]?.upload;
  const first = (sets: (upload: Configured["upload"]) => boolean) =>
    groups.find((g) => sets(uploadOf(g.name)))?.name ?? DEFAULT;
  const queue = first((upload) => setsAny([upload?.slots, upload?.strategy]));
  const speed = first((upload) => setsAny(upload?.speed_limit));
  return {
    queueGroup: queue,
    // 0 is every slot, and no limit on the speed
    slots: uploadOf(queue)?.slots || null,
    speedLimitGroup: speed,
    speedLimit: uploadOf(speed)?.speed_limit || null,
    limits: []
  };
};

/** What the directory knows of `username`, the `n`th user */
const known = (username: string, n: number) => {
  const theirDownloads = downloads().filter((t) => t.username === username);
  const theirUploads = uploads().filter((t) => t.username === username);
  const { buddy, isPrivileged, countryCode, fileCount, directoryCount } = facts(username, n);
  const groups = groupsOf(username, n);
  const blocked = BLOCKED.indexOf(username);
  return {
    username,
    known: true,
    firstSeenAt: ago(60 * 24 * (5 + ((n * 37) % 300))),
    lastSeenAt: ago((n * 53) % 3_000),
    presence: blocked >= 0 ? "offline" : PRESENCE[n % PRESENCE.length],
    presenceAt: ago((n * 17) % 600),
    isPrivileged,
    countryCode,
    groups,
    uploads: uploadsFrom(groups),
    block: blocked >= 0 ? block(username, blocked) : null,
    buddy: buddy ? { notifyPresence: n % 2 === 0 } : null,
    muted: n === 22,
    conversation: null,
    endpoint: { address: address(n + 100), port: 2234 + (n % 20) },
    statistics: {
      uploadSpeed: 90_000 + ((n * 911_017) % 11_000_000),
      uploadCount: (n * 277) % 9_000,
      fileCount,
      directoryCount,
      fetchedAt: ago(n % 50),
      stale: n % 11 === 7
    },
    theirDownloads,
    theirUploads
  };
};

const DESCRIPTIONS = [
  "Mostly jazz and field recordings. Please don't queue more than two albums at once.",
  "",
  "vinyl rips only, 24/96 where I can. say hi!",
  "Slow connection, please be patient. Buddies get priority.",
  "Collector of obscure post-rock and anything on cassette.\n\nI'm in the post-rock room most evenings."
];

/** The notes we keep on some users, which they never see */
const NOTES = [
  "shares the full Lumen Tides catalogue in flac",
  undefined,
  "good for 24-bit jazz, slow evenings",
  undefined,
  undefined,
  "asked to be messaged before queueing",
  undefined,
  "has the out-of-print cassettes"
];

const summary = (username: string, n: number): Summary => {
  const { theirDownloads, theirUploads, ...rest } = known(username, n);
  const said = messageFigures(username);
  const notes = NOTES[n % 9] ?? null;
  return {
    ...rest,
    description: DESCRIPTIONS[n % DESCRIPTIONS.length] || null,
    notes,
    info: {
      fetchedAt: ago(n % 120),
      stale: false,
      hasFreeUploadSlot: n % 4 !== 3,
      hasPicture: n % 3 === 0,
      pictureUrl: n % 3 === 0 ? `/api/v0/users/${encodeURIComponent(username)}/picture` : null,
      queueLength: n % 4 === 3 ? 12 + n : 0,
      uploadSlots: 2 + (n % 4)
    },
    figures: {
      downloads: counts(theirDownloads, earlier(n)),
      uploads: counts(theirUploads, earlier(n + 5)),
      messages: said.counts,
      lastTransferAt: theirDownloads.length + theirUploads.length ? ago(n * 7) : null,
      lastMessageAt: said.lastAt
    },
    unreadMessages: said.counts.unread,
    activeTransfers: [...theirDownloads, ...theirUploads].filter((t) => t.state === "inProgress")
      .length
  };
};

/** What the directory shows of `username` */
export const byName = (username: string) => {
  const n = USERS.indexOf(username);
  return summary(username, n >= 0 ? n : USERS.length + 3);
};

const profile = (username: string): Schemas["UserProfile"] => {
  const n = Math.max(0, USERS.indexOf(username));
  const { theirDownloads, theirUploads, ...rest } = known(username, n);
  const s = byName(username);
  return {
    ...rest,
    notes: s.notes ?? "",
    info: s.info ? { ...s.info, description: s.description ?? "" } : null,
    figures: {
      downloads: withBytes(theirDownloads, earlier(n)),
      uploads: withBytes(theirUploads, earlier(n + 5)),
      messages: s.figures.messages,
      lastTransferAt: s.figures.lastTransferAt,
      lastMessageAt: s.figures.lastMessageAt
    }
  };
};

/** The order the directory sorts in */
const sorted = (users: Summary[], sort: string | null, order: string | null) => {
  const key: Record<string, (s: Summary) => number | string> = {
    username: (s) => s.username.toLowerCase(),
    lastSeen: (s) => s.lastSeenAt ?? "",
    firstSeen: (s) => s.firstSeenAt ?? "",
    uploads: (s) => s.figures.uploads.succeeded,
    downloads: (s) => s.figures.downloads.succeeded
  };
  const by = key[sort ?? "username"] ?? key.username;
  const sign = order === "desc" ? -1 : 1;
  return [...users].sort((a, b) => (by(a) < by(b) ? -sign : by(a) > by(b) ? sign : 0));
};

const directory = (query: URLSearchParams): Schemas["Page_UserSummary"] => {
  const q = query.get("q")?.toLowerCase();
  const group = query.get("group");
  const presence = query.get("presence");
  const users = USERS.map(summary).filter(
    (s) =>
      (!q ||
        s.username.toLowerCase().includes(q) ||
        s.groups.some((g) => g.rules.includes("manual") && g.name.includes(q))) &&
      (!group || s.groups.some((g) => g.name === group)) &&
      (query.get("buddy") !== "true" || s.buddy) &&
      (query.get("blocked") !== "true" || s.block) &&
      (!presence || s.presence === presence) &&
      (query.get("hasTransfers") !== "true" ||
        s.figures.downloads.succeeded + s.figures.uploads.succeeded > 0)
  );
  const offset = Number(query.get("offset") ?? 0);
  const limit = Number(query.get("limit") ?? 50);
  return {
    total: users.length,
    items: sorted(users, query.get("sort"), query.get("order")).slice(offset, offset + limit)
  };
};

/** What `username` shares: an album folder per album, its tracks in it, some folders locked */
const shares = (username: string): Schemas["BrowseResponse"] => {
  const n = Math.max(0, USERS.indexOf(username));
  const { root, separator: sep } = shareRoot(username);
  const albums = ALBUMS.filter((_, i) => (i + n) % 3 !== 0);
  const artists = [...new Set(albums.map((a) => a.artist))];
  const directories: Schemas["Directory"][] = [
    { name: root, fileCount: 0, files: [] },
    ...artists.map((artist) => ({ name: `${root}${sep}${artist}`, fileCount: 0, files: [] })),
    ...albums.map((album) => ({
      name: `${root}${sep}${album.artist}${sep}${albumFolder(album)}`,
      fileCount: album.tracks.length,
      files: album.tracks.map((t, k) => ({
        ...file(username, album, k),
        filename: trackFile(album, t),
        size: trackSize(album, t)
      }))
    }))
  ];
  const locked = ALBUMS.filter((_, i) => (i + n) % 7 === 0).map((album) => ({
    name: `${root}${sep}Private${sep}${albumFolder(album)}`,
    fileCount: album.tracks.length,
    files: album.tracks.map((t, k) => ({
      ...file(username, album, k, true),
      filename: trackFile(album, t)
    }))
  }));
  return {
    directories,
    directoryCount: directories.length,
    lockedDirectories: locked,
    lockedDirectoryCount: locked.length
  };
};

/** A picture for `name`: its initial on a color of its own */
export const picture = (name: string) => {
  const hue = [...name].reduce((h, c) => (h * 31 + c.charCodeAt(0)) % 360, 11);
  const initial = [...name][0]?.toUpperCase() ?? "?";
  return {
    type: "image/svg+xml",
    body: Buffer.from(
      `<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 256 256">` +
        `<rect width="256" height="256" fill="hsl(${hue} 55% 42%)"/>` +
        `<circle cx="190" cy="70" r="90" fill="hsl(${(hue + 40) % 360} 60% 60%)" opacity="0.5"/>` +
        `<text x="128" y="160" font-family="sans-serif" font-size="120" fill="white" text-anchor="middle">${initial}</text>` +
        `</svg>`
    )
  };
};

const INTERESTS = [
  "field recordings",
  "post-rock",
  "free jazz",
  "modular synths",
  "vinyl",
  "ambient",
  "folk",
  "tape loops",
  "krautrock",
  "chamber pop"
];

const interestsOf = (n: number): Schemas["Interests"] => ({
  liked: INTERESTS.filter((_, i) => (i + n) % 3 === 0),
  hated: INTERESTS.filter((_, i) => (i + n) % 7 === 5)
});

const recommendations = (seed: number): Schemas["Recommendations"] => ({
  recommended: INTERESTS.map((interest, i) => ({ interest, score: 40 - ((i * 7 + seed) % 37) })),
  unrecommended: ["airhorn remixes", "ringtones"].map((interest, i) => ({
    interest,
    score: -3 - i
  }))
});

/** Every group, highest first, everyone's, then the names the options lost that still have members */
const groupList = (): Schemas["GroupList"] => {
  const held = USERS.map((username, n) => groupsOf(username, n).map((g) => g.name));
  const visibleTo = option("shares.visible_to") as Record<string, string[]>;
  const listed = (
    name: string,
    group: Configured | undefined,
    members: number
  ): Schemas["GroupSummary"] => ({
    ...shown(name, group, group && name !== DEFAULT ? rulesOf(group) : []),
    members,
    shares: Object.keys(visibleTo).filter((alias) => !!group && visibleTo[alias].includes(name))
  });
  const groups = configured();
  const counted = (name: string) => held.filter((names) => names.includes(name)).length;
  const gone = [...byHand].filter(([name, users]) => users.size && !(name in groups));
  return {
    groups: [
      ...ordered().map(([name, group]) => listed(name, group, counted(name))),
      listed(DEFAULT, groups[DEFAULT], USERS.length),
      ...gone.map(([name]) => listed(name, undefined, counted(name)))
    ]
  };
};

/** What a user's transfers sort by, each sort's own order when the query names none */
const TRANSFER_SORTS: Record<
  Schemas["TransferSort"],
  { by: (t: Schemas["Transfer"]) => string | number; order: Schemas["SortOrder"] }
> = {
  requestedAt: { by: (t) => t.requestedAt, order: "desc" },
  endedAt: { by: (t) => t.endedAt ?? "", order: "desc" },
  username: { by: (t) => t.username, order: "asc" },
  filename: { by: (t) => t.filename, order: "asc" },
  size: { by: (t) => t.size, order: "desc" },
  progress: { by: (t) => t.percentComplete, order: "desc" }
};

const theirTransfers = (username: string, query: URLSearchParams): Schemas["Page_Transfer"] => {
  const direction = query.get("direction");
  const all = [...downloads(), ...uploads()].filter(
    (t) => t.username === username && (!direction || t.direction === direction)
  );
  const sort = TRANSFER_SORTS[(query.get("sort") ?? "requestedAt") as Schemas["TransferSort"]];
  const sign = (query.get("order") ?? sort.order) === "desc" ? -1 : 1;
  all.sort((a, b) => (sort.by(a) < sort.by(b) ? -sign : sort.by(a) > sort.by(b) ? sign : 0));
  const offset = Number(query.get("offset") ?? 0);
  return {
    total: all.length,
    items: all.slice(offset, offset + Number(query.get("limit") ?? 50))
  };
};

type Activity = Schemas["UserActivity"];

/**
 * A page of what happened with `username`, newest first, as the daemon merges it. A page's
 * `next` is the place its end has in the whole list
 */
const theirActivity = (username: string, query: URLSearchParams): Schemas["UserActivityPage"] => {
  const dayIn = new Intl.DateTimeFormat("en-CA", {
    year: "numeric",
    month: "2-digit",
    day: "2-digit",
    timeZone: query.get("timeZone") ?? "UTC"
  });
  const days = Map.groupBy(messageTimes(username), (at) => dayIn.format(new Date(at)));
  const all: Activity[] = [
    ...[...downloads(), ...uploads()]
      .filter((t) => t.username === username)
      .map((t): Activity => ({
        kind: "transfer",
        at: t.endedAt ?? t.requestedAt,
        id: t.id,
        direction: t.direction,
        filename: t.filename,
        state: t.state,
        error: t.error
      })),
    ...[...days].map(([day, times]): Activity => ({
      kind: "messages",
      at: times.toSorted().at(-1) ?? "",
      day,
      count: times.length
    })),
    ...blockEvents(username).map((e): Activity =>
      e.type === "userBlocked"
        ? { kind: "blocked", at: e.raisedAt, id: e.id, by: e.data.by, reason: e.data.reason }
        : { kind: "unblocked", at: e.raisedAt, id: e.id, by: e.data.by, reason: e.data.reason }
    )
  ].toSorted((a, b) => Date.parse(b.at) - Date.parse(a.at));
  const start = Number(query.get("cursor") ?? 0) + Number(query.get("offset") ?? 0);
  const end = start + Number(query.get("limit") ?? 50);
  return {
    items: all.slice(start, end),
    total: all.length,
    next: end < all.length ? String(end) : null
  };
};

export const userRoutes: Route[] = [
  get("/api/v0/users", ({ query }) => directory(query)),
  get("/api/v0/users/{username}/summary", ({ path }) => byName(path.username)),
  get("/api/v0/users/{username}/profile", ({ path }) => profile(path.username)),
  get("/api/v0/users/{username}/browse", ({ path }) => shares(path.username)),
  get("/api/v0/users/{username}/browse/status", ({ path }) => ({
    username: path.username,
    size: 1_204_331,
    bytesTransferred: 1_204_331,
    bytesRemaining: 0,
    percentComplete: 100
  })),
  json("post", "/api/v0/users/{username}/directory", ({ path, body }) =>
    shares(path.username).directories.filter((d) => d.name === body.directory)
  ),
  get(
    "/api/v0/users/{username}/endpoint",
    ({ path }) => byName(path.username).endpoint ?? { address: address(1), port: 2234 }
  ),
  get("/api/v0/users/{username}/interests", ({ path }) =>
    interestsOf(Math.max(0, USERS.indexOf(path.username)))
  ),
  get("/api/v0/users/{username}/transfers", ({ path, query }) =>
    theirTransfers(path.username, query)
  ),
  get("/api/v0/users/{username}/activity", ({ path, query }) =>
    theirActivity(path.username, query)
  ),
  bytes("get", "/api/v0/users/{username}/picture", ({ path }) => picture(path.username)),
  bytes("get", "/api/v0/blocks/export", ({ query }) =>
    query.get("format") === "text"
      ? {
          type: "text/plain; charset=utf-8",
          body: new TextEncoder().encode(BLOCKED.map((u) => `${u}\n`).join(""))
        }
      : {
          type: "application/json",
          body: new TextEncoder().encode(JSON.stringify(BLOCKED.map(block)))
        }
  ),
  get("/api/v0/blocks", () => ({
    rules: {
      networks: BLOCK_RULES.networks,
      countries: BLOCK_RULES.countries,
      patterns: BLOCK_RULES.patterns,
      blocklistFile: { path: BLOCK_RULES.file, entries: 214 },
      groups: ordered()
        .filter(([, group]) => group.blocked_from?.length)
        .map(([name]) => name)
    },
    users: BLOCKED.map(block)
  })),
  json("put", "/api/v0/users/{username}/block", ({ path, body }) => ({
    ...block(path.username, 0),
    reason: body.reason ?? "",
    scopes: body.scopes ?? ["uploads"],
    addresses: []
  })),
  json("post", "/api/v0/blocks/import", () => ({ added: 0, skipped: 0 })),
  get("/api/v0/country-database", () => ({ source: "dbIpLite", refreshedAt: ago(9_000) })),
  get("/api/v0/groups", groupList),
  empty("put", "/api/v0/users/{username}/groups", ({ path, body }) => {
    for (const users of byHand.values()) users.delete(path.username);
    for (const name of body.groups) putIn(name, path.username);
  }),
  json("delete", "/api/v0/groups/{name}/members", ({ path }) => ({
    users: letGo(path.name).length
  })),
  json("post", "/api/v0/groups/{name}/members/move", ({ path, body }) => {
    const moved = letGo(path.name);
    for (const username of moved) putIn(body.to, username);
    return { users: moved.length };
  }),
  get("/api/v0/recommendations/popular", () => recommendations(3)),
  get("/api/v0/recommendations", () => recommendations(1)),
  get("/api/v0/interests/{interest}/recommendations", ({ path }) =>
    recommendations(path.interest.length)
  ),
  get("/api/v0/recommendations/users", () =>
    USERS.slice(0, 20).map((username, i) => ({ username, rating: 20 - i }))
  ),
  get("/api/v0/interests/{interest}/users", ({ path }) =>
    USERS.filter((_, i) => (i + path.interest.length) % 4 === 0)
  )
];
