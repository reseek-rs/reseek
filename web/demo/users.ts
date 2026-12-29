/**
 * The users directory, each user's profile, shares, picture and interests, the groups they are
 * in and who is blocked
 */

import type { Schemas } from "../src/lib/api/client.ts";
import { messageFigures } from "./chat.ts";
import { ago } from "./clock.ts";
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
import { bytes, get, json, type Route } from "./router.ts";
import { file } from "./searches.ts";
import { downloads, uploads } from "./transfers.ts";

type Summary = Schemas["UserSummary"];
type Transfer = Schemas["Transfer"];

/**
 * The groups users are put in by hand, with the colors they show in and the upload settings
 * each one sets over the default group's
 */
export const GROUPS: {
  name: string;
  color: string;
  members: string[];
  upload: Record<string, unknown>;
  /** what its members are told in place of what everyone is */
  answers?: Record<string, unknown>;
  /** the countries whose users are its members, for one no one is put in */
  countries?: string[];
}[] = [
  {
    name: "friends",
    color: "blue",
    members: [USERS[0], USERS[2], USERS[3], USERS[12]],
    upload: { slots: 3 },
    answers: {
      description:
        "Hi {{user}}! You have taken {{sent_to_user}} from me so far.\n\n" +
        "{{shared_files}} files to browse, {{slots}} slots, {{queue_length}} waiting.",
      picture: "/var/lib/reseek/profile/friends.jpg",
      free_slot: "yes",
      queue_length: 0
    }
  },
  {
    name: "jazz_heads",
    color: "teal",
    members: [USERS[10], USERS[24], USERS[47], USERS[54]],
    upload: { strategy: "firstinfirstout" }
  },
  {
    name: "slow_peers",
    color: "amber",
    members: [USERS[4], USERS[33]],
    upload: { speed_limit: 256, slots: 1 },
    answers: { queue_length: 40, queue_place: 40, refusal_reason: "Try again tomorrow, {{user}}" }
  },
  {
    name: "nordic",
    color: "green",
    members: [],
    upload: { slots: 2 },
    answers: { description: "Hej! {{user}} from {{country}}", picture: "" },
    countries: ["SE", "NO", "DK", "FI"]
  }
];

/** The groups of the default configuration but everyone's, each with its rule */
const SHIPPED = {
  privileged: { rules: ["privileged"], color: "violet" },
  buddies: { rules: ["buddies"], color: "green" },
  leechers: { rules: ["sharesFewerThan"], color: "orange" }
} satisfies Record<string, { rules: Schemas["GroupRule"][]; color: string }>;

/** A group of the default configuration as a user in it shows it */
const shipped = (name: keyof typeof SHIPPED): Schemas["UserGroup"] => ({
  name,
  defined: true,
  uploadSettings: name !== "leechers",
  ...SHIPPED[name]
});

/**
 * Who is refused beyond the users blocked by name: names, networks, countries and a blocklist file
 */
export const BLOCK_RULES = {
  patterns: ["_leech_", "^bot\\d{3,}$"],
  networks: ["203.0.113.64/26"],
  countries: ["KP"],
  file: "/etc/reseek/blocklist.txt"
};

const BUDDIES = [USERS[0], USERS[2], USERS[3], USERS[6], USERS[12], USERS[24], USERS[40]];
const BLOCKED = [USERS[57], USERS[58]];
const PRESENCE: Schemas["UserPresence"][] = ["Online", "Online", "Away", "Offline"];

/** What we moved with the `n`th user before the transfers listed now, which a cleanup took away */
const earlier = (n: number) => ({ succeeded: (n * 37) % 120, failed: (n * 7) % 9 });

const counts = (
  list: Transfer[],
  before = { succeeded: 0, failed: 0 }
): Schemas["TransferCounts"] => ({
  succeeded: before.succeeded + list.filter((t) => t.state === "Completed, Succeeded").length,
  failed:
    before.failed +
    list.filter((t) => t.state.startsWith("Completed") && t.state !== "Completed, Succeeded")
      .length,
  active: list.filter((t) => t.state === "InProgress" || t.state === "Initializing").length,
  queued: list.filter((t) => t.state.startsWith("Queued") || t.state === "Requested").length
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

/** What the directory knows of `username`, the `n`th user */
const known = (username: string, n: number) => {
  const theirDownloads = downloads().filter((t) => t.username === username);
  const theirUploads = uploads().filter((t) => t.username === username);
  const countryCode = n % 9 === 8 ? null : COUNTRIES[n % COUNTRIES.length];
  const groups = GROUPS.filter(
    (g) => g.members.includes(username) || (countryCode && g.countries?.includes(countryCode))
  ).map((g): Schemas["UserGroup"] => ({
    name: g.name,
    rules: [g.countries ? "countries" : "manual"],
    defined: true,
    uploadSettings: false,
    color: g.color
  }));
  const buddy = BUDDIES.includes(username);
  const isPrivileged = n % 5 === 1;
  const queue = isPrivileged ? "privileged" : buddy ? "buddies" : "default";
  const blocked = BLOCKED.indexOf(username);
  return {
    username,
    known: true,
    firstSeenAt: ago(60 * 24 * (5 + ((n * 37) % 300))),
    lastSeenAt: ago((n * 53) % 3_000),
    presence: blocked >= 0 ? "Offline" : PRESENCE[n % PRESENCE.length],
    presenceAt: ago((n * 17) % 600),
    isPrivileged,
    countryCode,
    groups: [
      ...(isPrivileged ? [shipped("privileged")] : []),
      ...(buddy ? [shipped("buddies")] : []),
      ...groups
    ],
    uploads: {
      queue,
      slots: queue === "default" ? 2 : null,
      speed: queue,
      speedLimit: null,
      limits: []
    },
    block: blocked >= 0 ? block(username, blocked) : null,
    buddy: buddy ? { notifyPresence: n % 2 === 0 } : null,
    muted: n === 22,
    conversation: null,
    endpoint: { address: address(n + 100), port: 2234 + (n % 20) },
    statistics: {
      averageSpeed: 90_000 + ((n * 911_017) % 11_000_000),
      uploadCount: (n * 277) % 9_000,
      fileCount: 400 + ((n * 7_919) % 90_000),
      directoryCount: 30 + ((n * 467) % 6_000),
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
    activeTransfers: [...theirDownloads, ...theirUploads].filter((t) => t.state === "InProgress")
      .length
  };
};

const SUMMARIES = USERS.map(summary);

/** What the directory shows of `username` */
export const byName = (username: string) => {
  const n = USERS.indexOf(username);
  return n >= 0 ? (SUMMARIES[n] ?? summary(username, n)) : summary(username, USERS.length + 3);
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
  const users = SUMMARIES.filter(
    (s) =>
      (!q || s.username.toLowerCase().includes(q)) &&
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

/** How many users the directory has in the group `name` */
const inGroup = (name: string) =>
  SUMMARIES.filter((s) => s.groups.some((g) => g.name === name)).length;

/** Every group, highest first, everyone's last */
export const groupList = (): Schemas["GroupList"] => ({
  groups: [
    { ...shipped("privileged"), members: inGroup("privileged"), shares: [] },
    {
      ...shipped("buddies"),
      members: BUDDIES.length,
      shares: ["[vinyl rips] /srv/music/vinyl"]
    },
    ...GROUPS.map((g) => ({
      name: g.name,
      rules: g.countries ? ["countries" as const] : [],
      defined: true,
      uploadSettings: Object.keys(g.upload).length > 0,
      color: g.color,
      members: inGroup(g.name),
      shares: []
    })),
    { ...shipped("leechers"), members: inGroup("leechers"), shares: [] },
    {
      name: "default",
      rules: [],
      defined: true,
      uploadSettings: true,
      color: "blue",
      members: USERS.length,
      shares: []
    }
  ]
});

/** How many users the group `name` has */
const members = (name: string) => groupList().groups.find((g) => g.name === name)?.members ?? 0;

/** What a user's transfers sort by, each sort's own order when the query names none */
const TRANSFER_SORTS: Record<
  Schemas["TransferSort"],
  { by: (t: Schemas["Transfer"]) => string | number; order: Schemas["SortOrder"] }
> = {
  requestedAt: { by: (t) => t.requestedAt, order: "desc" },
  endedAt: { by: (t) => t.endedAt ?? "", order: "desc" },
  username: { by: (t) => t.username, order: "asc" },
  filename: { by: (t) => t.filename, order: "asc" },
  size: { by: (t) => t.size, order: "desc" }
};

/** The state categories a user's transfers are read in by the profile's activity */
const CATEGORIES: Partial<
  Record<Schemas["TransferStateCategory"], (t: Schemas["Transfer"]) => boolean>
> = {
  Queued: (t) => t.state === "Requested" || t.state.startsWith("Queued"),
  InProgress: (t) => t.state === "Initializing" || t.state === "InProgress",
  Completed: (t) => t.state.startsWith("Completed")
};

const theirTransfers = (username: string, query: URLSearchParams): Schemas["Page_Transfer"] => {
  const direction = query.get("direction");
  const state = CATEGORIES[query.get("state") as Schemas["TransferStateCategory"]];
  const all = [...downloads(), ...uploads()].filter(
    (t) =>
      t.username === username && (!direction || t.direction === direction) && (!state || state(t))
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
  bytes("get", "/api/v0/users/{username}/picture", ({ path }) => picture(path.username)),
  bytes("get", "/api/v0/users/blocked/export", ({ query }) =>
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
  get("/api/v0/users/blocked", () => ({
    rules: {
      networks: BLOCK_RULES.networks,
      countries: BLOCK_RULES.countries,
      patterns: BLOCK_RULES.patterns,
      blocklistFile: { path: BLOCK_RULES.file, entries: 214 }
    },
    users: BLOCKED.map(block)
  })),
  json("put", "/api/v0/users/{username}/block", ({ path, body }) => ({
    ...block(path.username, 0),
    reason: body.reason ?? "",
    scopes: body.scopes ?? ["uploads"],
    addresses: []
  })),
  json("post", "/api/v0/users/blocked/import", () => ({ added: 0, skipped: 0 })),
  get("/api/v0/users/country-database", () => ({ source: "dbIpLite", refreshedAt: ago(9_000) })),
  get("/api/v0/groups", groupList),
  json("delete", "/api/v0/groups/{name}/members", ({ path }) => ({ users: members(path.name) })),
  json("post", "/api/v0/groups/{name}/members/move", ({ path }) => ({ users: members(path.name) })),
  get("/api/v0/interests/popular", () => recommendations(3)),
  get("/api/v0/interests/recommendations", () => recommendations(1)),
  get("/api/v0/interests/{interest}/recommendations", ({ path }) =>
    recommendations(path.interest.length)
  ),
  get("/api/v0/interests/similar-users", () =>
    USERS.slice(0, 20).map((username, i) => ({ username, rating: 20 - i }))
  ),
  get("/api/v0/interests/{interest}/users", ({ path }) =>
    USERS.filter((_, i) => (i + path.interest.length) % 4 === 0)
  )
];
