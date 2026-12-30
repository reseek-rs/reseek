import { createHash } from "node:crypto";

import type { Page } from "@playwright/test";

import type { Schemas } from "../../src/lib/api/client";
import { EPOCH, frameText } from "../../src/lib/testing/frames.ts";
import { layout, spectra, spectrogram, waveform } from "./pictures.ts";
import type { FakeStream } from "./scale/stream.ts";

/** A time on the evening the fakes take place */
const at = (minute: number, second = 0) =>
  new Date(Date.UTC(2026, 9, 27, 18, minute, second)).toISOString();

/**
 * The first frame of the live stream numbered `stream` over `topics`, for the built-in
 * administrator, from a daemon running `version` whose clock reads `openedAt`
 */
export const helloFrame = (
  topics: string[],
  version: Schemas["VersionInfo"] = {
    current: "0.0.0",
    full: "0.0.0",
    latest: null,
    isUpdateAvailable: false,
    isCanary: false,
    isDevelopment: false,
    latestUrl: null,
    install: "standalone"
  },
  openedAt = at(30),
  stream = 1
) =>
  frameText(1, "hello", {
    principal: { name: "reseek", role: "administrator" },
    stream,
    resumed: false,
    epoch: EPOCH,
    openedAt,
    topics,
    version
  } satisfies Schemas["Hello"]);

/**
 * Marks the test daemon connected to a server, which it never is, so what is offered only while
 * connected shows: the live stream's application frames carry the daemon's own state, connected
 */
export const fakeConnected = async (page: Page) => {
  // a fulfilled stream ends at once and the app opens it again every few seconds, so the
  // daemon is read once: a read still under way when the test ends would fail it
  let snapshot: Promise<[Schemas["State"], unknown]> | undefined;
  await page.route("**/api/v0/live**", async (route) => {
    // the daemon holds no stream answered here, so it could not change one's topics: the page
    // opens a stream for them instead
    if (route.request().method() === "PUT") return route.fulfill({ status: 404 });
    const url = new URL(route.request().url());
    const topics = (url.searchParams.get("topics") ?? "").split(",");
    if (!topics.includes("application")) return route.continue();
    // read from here, where a name the browser maps, as reseek.test, does not resolve
    url.hostname = "127.0.0.1";
    const read = async <T>(path: string): Promise<T> => {
      const response = await route.fetch({
        url: url.href.replace(/live\?.*$/, path),
        headers: { ...route.request().headers(), accept: "application/json" }
      });
      return response.json();
    };
    // the app shows once it has the options too, which the daemon's snapshot sends after the state
    snapshot ??= Promise.all([read<Schemas["State"]>("application"), read<unknown>("options")]);
    const [state, options] = await snapshot;
    const connected = { ...state, server: { ...state.server, state: "loggedIn" as const } };
    return route.fulfill({
      headers: { "content-type": "text/event-stream" },
      body:
        helloFrame(topics) +
        frameText(1, "application.state", connected) +
        frameText(1, "application.options", options)
    });
  });
};

const MEMBERS = ["alice", "bob", "carol", "dave", "erin", "frank", "grace", "heidi"];

/** A message `username` said in `roomName`; the built-in account's own, or a mention of it */
export const roomMessage = (
  localId: number,
  sentAt: string,
  username: string,
  message: string,
  roomName = "indie"
) =>
  ({
    localId,
    sentAt,
    username,
    message,
    roomName,
    self: username === "reseek",
    isMention: message.includes("reseek"),
    hidden: false
  }) satisfies Schemas["RoomMessage"];

/** A joined room with nothing unread, as the list of joined rooms has it */
export const joinedRoom = (name: string, rest: Partial<Schemas["JoinedRoom"]> = {}) =>
  ({
    name,
    unread: 0,
    mentions: 0,
    notify: "mentions",
    userCount: 3,
    lastMessageAt: null,
    lastMessage: null,
    lastReadId: 0,
    refused: false,
    ...rest
  }) satisfies Schemas["JoinedRoom"];

/** A conversation with `username` with nothing unread, its messages left to their own call */
export const conversation = (username: string, rest: Partial<Schemas["Conversation"]> = {}) =>
  ({
    username,
    isActive: true,
    isServerNotice: false,
    unacknowledgedMessageCount: 0,
    hasUnacknowledgedMessages: false,
    notify: "all",
    draft: "",
    lastMessage: null,
    messages: null,
    ...rest
  }) satisfies Schemas["Conversation"];

/** A private message with `username`, read unless `rest` says otherwise */
const privateMessage = (
  localId: number,
  sentAt: string,
  username: string,
  direction: Schemas["MessageDirection"],
  message: string,
  rest: Partial<Schemas["PrivateMessage"]> = {}
) =>
  ({
    localId,
    id: localId,
    sentAt,
    username,
    direction,
    message,
    isAcknowledged: true,
    wasReplayed: false,
    autoReply: false,
    ...rest
  }) satisfies Schemas["PrivateMessage"];

/**
 * Answers the chat calls with one room, "indie", one conversation, with "alice", and two notices.
 * The daemon's own event stream lists no room and no conversation, and its lists replace what
 * the calls answered whenever they come after them: a spec that needs the two to stay is given
 * a `stream`, which then opens with the same ones
 */
export const fakeChat = async (page: Page, stream?: FakeStream) => {
  const said: [string, string][] = [
    ["alice", "anyone have the new boards of canada rip?"],
    ["bob", "yes, slsk://bob/Music/Boards%20of%20Canada/Tomorrow's%20Harvest/ in flac"],
    ["bob", "320 too if you want it smaller"],
    ["carol", "/me waves at everyone"],
    ["reseek", "thanks bob, grabbing it now"],
    ["dave", "reseek: did you see https://example.com/review ?"]
  ];
  const roomMessages = said.map(([username, message], n) =>
    roomMessage(n + 1, at(n), username, message)
  );
  const joined = [
    joinedRoom("indie", {
      userCount: MEMBERS.length,
      lastMessageAt: at(5),
      lastMessage: roomMessages.at(-1),
      lastReadId: 6
    })
  ];
  await page.route("**/api/v0/rooms/joined", (route) => route.fulfill({ json: joined }));
  // a pane opened before the joined rooms are read asks the history for the same page
  await page.route("**/api/v0/rooms/history/indie/messages**", (route) =>
    route.fulfill({ json: { messages: roomMessages, hasMore: false, gaps: [] } })
  );
  await page.route("**/api/v0/rooms/joined/indie**", (route) => {
    const url = new URL(route.request().url());
    if (url.pathname.endsWith("/messages")) {
      return route.fulfill({ json: { messages: roomMessages, hasMore: false, gaps: [] } });
    }
    return route.fulfill({
      json: {
        name: "indie",
        isPrivate: false,
        users: MEMBERS.map((username, n) => ({
          username,
          status: n % 3 === 2 ? "away" : "online",
          uploadSpeed: 400_000 * (n + 1),
          uploadCount: n,
          fileCount: 1000 * (n + 1),
          directoryCount: 40,
          countryCode: ["NL", "DE", "US", "FR"][n % 4],
          slotsFull: false,
          self: false
        })),
        tickers: [
          { username: "alice", ticker: "listening to Geogaddi", hidden: false },
          { username: "bob", ticker: "sharing the whole BoC catalog", hidden: false }
        ],
        messages: null
      } satisfies Schemas["Room"]
    });
  });
  const alice = conversation("alice");
  const notices = [
    "user carol hasn't enabled private room add. please message them and ask them to do so before trying to add them again.",
    "User carol is now a member of room tape-traders"
  ].map((message, n) => privateMessage(n + 1, at(20 + n), "server", "in", message));
  const messages = (
    [
      ["in", "hey, are you still sharing the warp records stuff?"],
      ["out", "yes, browse away"],
      ["in", "thanks!"]
    ] as const
  ).map(([direction, message], n) =>
    privateMessage(n + 1, at(10 + n), "alice", direction, message)
  );
  await page.route("**/api/v0/conversations**", (route) => {
    const url = new URL(route.request().url());
    if (url.pathname.endsWith("/api/v0/conversations")) return route.fulfill({ json: [alice] });
    if (url.pathname.endsWith("/conversations/server/messages")) {
      return route.fulfill({ json: { messages: notices, hasMore: false } });
    }
    if (url.pathname.endsWith("/conversations/server")) {
      return route.fulfill({
        json: conversation("server", { isServerNotice: true, lastMessage: notices.at(-1) })
      });
    }
    if (url.pathname.endsWith("/messages")) {
      return route.fulfill({ json: { messages, hasMore: false } });
    }
    return route.fulfill({ json: alice });
  });
  stream?.snapshot("rooms", () => [{ type: "rooms.list", data: joined }]);
  stream?.snapshot("conversations", () => [{ type: "conversations.list", data: [alice] }]);
};

/** The id of the finished search `fakeSearch` answers for */
export const SEARCH_ID = "6f1c9a52-0d1e-4c43-9d55-3a1f0b6e7a10";

/** A shared file as a search response or a browse lists it */
export const file = (filename: string, size = 4_000_000) =>
  ({
    filename,
    size,
    code: 1,
    extension: filename.slice(filename.lastIndexOf(".") + 1),
    isLocked: false,
    attributeCount: 0,
    attributes: [],
    bitRate: 320,
    durationSeconds: 200
  }) satisfies Schemas["File"];

/** `username`'s response to a search, with a free slot and `files` all `size` long */
export const response = (username: string, speed: number, files: string[], size?: number) =>
  ({
    username,
    country: "NL",
    token: 1,
    hasFreeUploadSlot: true,
    uploadSpeed: speed,
    queueLength: 0,
    fileCount: files.length,
    files: files.map((f) => file(f, size)),
    lockedFileCount: 0,
    lockedFiles: []
  }) satisfies Schemas["SearchResponse"];

/** Answers the search page's calls with one finished search and its responses */
export const fakeSearch = async (page: Page) => {
  const responses = [
    response("alice", 3_000_000, [
      "@@a\\Music\\Album\\01 One.flac",
      "@@a\\Music\\Album\\02 Two.flac",
      "@@a\\Music\\Other\\03 Three.mp3"
    ]),
    // the widest speed and size the formatters write, which their columns must hold
    response("bob", 1023.9 * 1024, ["music/x/1.flac", "music/x/2.flac"], 1023.99 * 1024 ** 3)
  ];
  await page.route(`**/api/v0/searches/${SEARCH_ID}**`, (route) => {
    const url = new URL(route.request().url());
    if (url.pathname.endsWith("/responses")) return route.fulfill({ json: responses });
    return route.fulfill({
      json: {
        id: SEARCH_ID,
        searchText: "album",
        token: 1,
        state: "timedOut",
        startedAt: "2026-10-26T10:00:00Z",
        endedAt: "2026-10-26T10:00:15Z",
        responseCount: 2,
        fileCount: 5,
        lockedFileCount: 0,
        responseBytes: 0,
        responses: null,
        scope: { type: "network", subjects: [] }
      } satisfies Schemas["Search"]
    });
  });
};

/** `count` finished transfers with three users, as a report sums them */
export const summary = (count: number) =>
  ({
    count,
    totalBytes: count * 40_000_000,
    distinctUsers: 3,
    averageSpeed: 900_000,
    averageWaitSeconds: 4,
    averageDurationSeconds: 30
  }) satisfies Schemas["TransferSummary"];

/** A folder of a browse, with `files` in it */
export const dir = (name: string, files: string[]) =>
  ({
    name,
    fileCount: files.length,
    files: files.map((f) => file(f))
  }) satisfies Schemas["Directory"];

/**
 * Answers a browse of `username`'s shares with `directories`, never asking the daemon, so no other
 * test sees them. Their profile is left to the daemon, or to a route set before this one
 */
const sharesOf = (
  page: Page,
  username: string,
  directories: Schemas["Directory"][],
  lockedDirectories: Schemas["Directory"][] = []
) => {
  const base = `/api/v0/users/${encodeURIComponent(username)}/`;
  return page.route(
    (url) => url.pathname.includes(base),
    (route) => {
      const { pathname } = new URL(route.request().url());
      if (pathname.endsWith(`${base}profile`)) return route.fallback();
      if (!pathname.endsWith(`${base}browse`)) {
        return route.fulfill({ status: 404, json: { error: "not found" } });
      }
      return route.fulfill({
        json: {
          directories,
          directoryCount: directories.length,
          lockedDirectories,
          lockedDirectoryCount: lockedDirectories.length
        } satisfies Schemas["BrowseResponse"]
      });
    }
  );
};

/** Answers a browse of carol's shares with `directories`; the daemon has not heard of her */
export const carolShares = (
  page: Page,
  directories: Schemas["Directory"][],
  lockedDirectories: Schemas["Directory"][] = []
) => sharesOf(page, "carol", directories, lockedDirectories);

/** Answers a browse of carol's shares with three folders */
export const fakeBrowse = (page: Page) =>
  carolShares(page, [
    dir("@@c\\Music", []),
    dir("@@c\\Music\\Albums", ["1.flac"]),
    dir("@@c\\Music\\Bootlegs", ["2.flac"])
  ]);

/** When the files in a Files listing were made and changed */
const LISTED_AT = "2026-10-27T18:00:00Z";

/** A file in a Files listing, `relativePath` as the listing writes it */
export const listedFile = (relativePath: string, size = 30_000_000) =>
  ({
    attributes: [],
    createdAt: LISTED_AT,
    modifiedAt: LISTED_AT,
    relativePath,
    name: relativePath.slice(relativePath.lastIndexOf("/") + 1),
    size
  }) satisfies Schemas["FilesystemFile"];

/** A folder in a Files listing, its entries unread unless `rest` holds them */
export const listedFolder = (
  relativePath: string,
  name: string,
  rest: Pick<Schemas["FilesystemDirectory"], "directories" | "files"> = {
    directories: null,
    files: null
  }
) =>
  ({
    attributes: ["directory"],
    createdAt: LISTED_AT,
    modifiedAt: LISTED_AT,
    relativePath,
    name,
    ...rest
  }) satisfies Schemas["FilesystemDirectory"];

/** What the daemon knows of `username`, someone we transferred with and messaged once */
export const user = (username: string, rest: Partial<Schemas["UserSummary"]> = {}) => {
  const counts = { succeeded: 2, failed: 0, active: 0, queued: 0, bytes: 0 };
  return {
    username,
    known: true,
    firstSeenAt: "2026-10-01T10:00:00Z",
    lastSeenAt: "2026-10-27T10:00:00Z",
    presence: "offline",
    presenceAt: "2026-10-27T09:00:00Z",
    isPrivileged: false,
    statistics: null,
    info: null,
    countryCode: "NL",
    groups: [
      {
        name: "jazz",
        rules: ["manual"],
        defined: true,
        uploadSettings: false,
        color: "teal",
        blockedFrom: []
      }
    ],
    uploads: {
      queueGroup: "default",
      slots: 10,
      speedLimitGroup: "default",
      speedLimit: null,
      limits: []
    },
    block: null,
    notes: null,
    description: null,
    muted: false,
    buddy: null,
    conversation: null,
    endpoint: null,
    figures: { downloads: counts, uploads: counts, messages: { in: 1, out: 1, unread: 0 } },
    unreadMessages: 0,
    activeTransfers: 0,
    ...rest
  } satisfies Schemas["UserSummary"];
};

/**
 * A fake transfer's id, in the form of a version 4 UUID: the same for the same direction, user
 * and file, as the daemon's id stays the same across reads of the list, which then keeps its rows
 */
export const transferId = (
  direction: Schemas["TransferDirection"],
  username: string,
  filename: string
) => {
  const hex = createHash("sha256").update(`${direction}\0${username}\0${filename}`).digest("hex");
  return [
    hex.slice(0, 8),
    hex.slice(8, 12),
    `4${hex.slice(13, 16)}`,
    `8${hex.slice(17, 20)}`,
    hex.slice(20, 32)
  ].join("-");
};

/** A transfer of `filename` with `username`, a finished download unless told otherwise */
export const transfer = (
  filename: string,
  state: Schemas["TransferState"] = "succeeded",
  size = 1000,
  username = "alice",
  direction: Schemas["TransferDirection"] = "download"
) =>
  ({
    id: transferId(direction, username, filename),
    username,
    direction,
    filename,
    size,
    state,
    requestedAt: "2026-10-26T10:00:00Z",
    bytesTransferred: state === "inProgress" ? size * 0.4 : size,
    averageSpeed: state === "inProgress" ? 100 : 0,
    percentComplete: state === "inProgress" ? 40 : 100,
    attempts: 1,
    paused: false,
    waitingForUser: false,
    removed: false
  }) satisfies Schemas["Transfer"];

/** `username`'s downloads in one remote folder, `directory`, as the list of downloads groups them */
export const userDownloads = (username: string, files: Schemas["Transfer"][], directory = "d") =>
  ({
    username,
    directories: [{ directory, fileCount: files.length, files }]
  }) satisfies Schemas["UserTransfers"];

/** Answers the list of downloads with `users`, read again on every call */
export const fakeDownloadList = (page: Page, users: () => Schemas["UserTransfers"][]) =>
  page.route(
    (url) => url.pathname.endsWith("/api/v0/transfers/downloads/by-user"),
    (route) => route.fulfill({ json: users() })
  );

/** The finished download of alice's 2.flac, which `fakeAnalysis` has a report of */
export const ANALYZED_DOWNLOAD = "2f1ac000-0000-4000-8000-000000000002";

/**
 * Answers the downloads list with alice's two folders, one download running and one done, and
 * one of bob's as large as a size gets
 */
export const fakeDownloads = async (page: Page) => {
  const files = [
    transfer("@@a\\Music\\One\\1.flac", "inProgress"),
    {
      ...transfer("@@a\\Music\\Two\\2.flac"),
      id: ANALYZED_DOWNLOAD,
      localPath: "/downloads/alice/Two/2.flac"
    }
  ];
  const large = [transfer("@@b\\Big\\3.flac", "succeeded", 1023.99 * 1024 ** 3, "bob")];
  await fakeDownloadList(page, () => [
    userDownloads("alice", files),
    userDownloads("bob", large, "b")
  ]);
};

/** A browse of carol's shares with `n` folders, fifty to an artist */
export const wideBrowse = async (page: Page, n: number) => {
  const directories = [dir("@@c\\Music", [])];
  for (let a = 0; directories.length < n; a++) {
    directories.push(dir(`@@c\\Music\\Artist ${String(a).padStart(3, "0")}`, []));
    for (let b = 0; b < 49 && directories.length < n; b++) {
      directories.push(
        dir(
          `@@c\\Music\\Artist ${String(a).padStart(3, "0")}\\Album ${String(b).padStart(2, "0")}`,
          ["1.flac"]
        )
      );
    }
  }
  await carolShares(page, directories);
};

/** A report of a 128 kbps transcode `duration` seconds long, with the judgment `override` */
const report = (
  override: Schemas["AnalysisOverride"] | null,
  file: { relativePath: string; transferId: string | null } = {
    relativePath: "alice/Two/2.flac",
    transferId: ANALYZED_DOWNLOAD
  },
  scale: Schemas["SpectrogramScale"] = "linear",
  duration = 30.5
) =>
  ({
    path: `/downloads/${file.relativePath}`,
    root: "downloads",
    ...file,
    size: 1000,
    analyzedAt: "2026-10-28T12:00:00Z",
    durationSeconds: duration,
    claimed: { codec: "flac", sampleRate: 44100, bitDepth: 16, channels: 2, bitRate: null },
    verdict: "likelyTranscode",
    confidence: 0.89,
    flags: [],
    grid: { codec: "MP3", encoder: "LAME" },
    encoderGuess: { profile: "MP3 ~128 kbps", confidence: 0.95 },
    summary:
      "100% of the time stops at 16.8 kHz with a sharp shelf, where an encoder at MP3 ~128 kbps cuts off.",
    measures: {
      cutoffHzHistogram: [[17000, 30]],
      cutoffMedianHz: 16774,
      shelfSharpnessDbP95: 61.8,
      topBandHoles: null,
      frameArtifactScore: 0.02,
      upsampleRatio: null,
      bitDepthEffective: 16,
      noiseFloorDbfs: -25,
      stereoCorrelation: 0.6,
      sideEnergyDb: -6,
      dcOffset: 0,
      clippedSamplesPct: 0,
      peakDbfs: -0.4
    },
    windows: Array.from({ length: Math.floor(duration) }, (_, t) => ({
      startSeconds: t,
      cutoffHz: 16774,
      shelfDb: 61.8,
      rmsDbfs: -20
    })),
    spectrogramUrl: "/api/v0/files/downloads/files/x/analysis/spectrogram",
    spectrogram: layout(duration, scale),
    override,
    limitations: ["Of several lossy generations, only the lowest cutoff shows"],
    stale: false
  }) satisfies Schemas["AudioAnalysis"];

/**
 * Answers every file's and download's analysis with the report of a transcode `duration` seconds
 * long, its spectrogram, waveform and window spectra and an empty queue, and the list of reports
 * with 2.flac's and track.flac's; a judgment put is kept and read back. With `stale`, a file's
 * report is one an older version made
 */
export const fakeAnalysis = async (page: Page, { stale = false, duration = 30.5 } = {}) => {
  let override: Schemas["AnalysisOverride"] | null = null;
  await page.route(
    (url) => /\/analysis(\/|$)/.test(url.pathname),
    (route) => {
      const { pathname } = new URL(route.request().url());
      const method = route.request().method();
      if (pathname.endsWith("/analysis/queue")) {
        return route.fulfill({
          json: { entries: [], backlog: 0 } satisfies Schemas["AnalysisQueue"]
        });
      }
      // the list the chips and filters read: the download's report, and one of a file in Files
      if (pathname.endsWith("/api/v0/analysis")) {
        return route.fulfill({
          json: {
            items: [
              { ...report(override), windows: null },
              { ...report(null, { relativePath: "track.flac", transferId: null }), windows: null }
            ],
            total: 2
          }
        });
      }
      const tile = new URL(route.request().url()).searchParams.get("tile");
      const piece = {
        tile: tile === null ? null : Number(tile),
        contentType: "application/octet-stream"
      };
      if (pathname.endsWith("/analysis/spectrogram")) {
        return route.fulfill({
          body: spectrogram(duration, piece.tile),
          contentType: piece.contentType
        });
      }
      if (pathname.endsWith("/analysis/waveform")) {
        return route.fulfill({
          body: waveform(duration, piece.tile),
          contentType: piece.contentType
        });
      }
      if (pathname.endsWith("/analysis/spectra")) {
        return route.fulfill({
          body: spectra(Math.floor(duration)),
          contentType: piece.contentType
        });
      }
      if (pathname.endsWith("/override")) {
        if (method === "PUT") {
          const body = route.request().postDataJSON() as Schemas["SetAnalysisOverride"];
          override = { ...body, by: "local:reseek", at: "2026-10-28T12:05:00Z" };
        } else {
          override = null;
        }
        return route.fulfill({ status: 204 });
      }
      if (method === "POST") {
        return route.fulfill({
          status: 409,
          json: { error: "The file has already been analyzed" }
        });
      }
      const json = report(override, undefined, "linear", duration);
      // an older version's report: the file, the reading and the judgment, nothing to draw
      if (stale)
        return route.fulfill({ json: { ...json, stale, spectrogram: null, windows: null } });
      return route.fulfill({ json });
    }
  );
};

/** Answers the batch analysis call: `each` says what became of each file it names, in order */
export const fakeBatch = async (
  page: Page,
  each: (file: Schemas["AnalysisTarget"]) => "queued" | "current" | "refused"
) => {
  await page.route("**/api/v0/analysis/batch", (route) => {
    const { files } = route.request().postDataJSON() as Schemas["AnalysisBatch"];
    const result: Schemas["AnalysisBatchQueued"] = {
      queued: 0,
      current: 0,
      refused: [],
      jobId: null
    };
    files.forEach((file, index) => {
      const outcome = each(file);
      if (outcome === "refused") result.refused.push({ index, error: "The file is gone" });
      else result[outcome]++;
    });
    return route.fulfill({ status: 202, json: result });
  });
};
