/** The log the System page tails, the log files on disk and the event log */

import type { Schemas } from "../src/lib/api/client.ts";
import { VERSION } from "./application.ts";
import { ago } from "./clock.ts";
import { address, ALBUMS, BRANCH, ME, remotePath, USERS } from "./names.ts";
import { bytes, get, type Route } from "./router.ts";
import { downloads, uploads } from "./transfers.ts";

type Level = Schemas["LogLevel"];

/** What the daemon says while it runs, each line with the module that says it */
const LINES: [Level, string, string, string?][] = [
  ["Information", "reseek::app", `reseek ${VERSION.current} started`],
  ["Information", "reseek_network::client", `logged in to the Soulseek server as ${ME}`],
  ["Information", "reseek_network::mapping", "port 50300 mapped with NAT-PMP"],
  ["Debug", "reseek_network::distributed", "distributed parent chosen", BRANCH.parent],
  ["Information", "reseek_shares::scan", "share scan finished: 18406 files in 1284 folders"],
  ["Debug", "reseek_downloads::task", "download started", USERS[0]],
  ["Warning", "reseek_downloads::attempt", "the peer did not connect back within 30 s", USERS[10]],
  ["Debug", "reseek_uploads::queue", "upload slot given", USERS[6]],
  ["Information", "reseek_relay::controller", "agent attic-nas connected"],
  ["Debug", "reseek_searches::running", "search answered by 41 users", "lantern"],
  ["Warning", "reseek_network::peer", "peer connection refused", USERS[13]],
  ["Error", "reseek_jobs::vacuum", "database vacuum failed: database is locked"],
  ["Debug", "reseek_analysis::worker", "analysis finished", "02 - Distant Signal.flac"],
  ["Information", "reseek::http", "listening on https://0.0.0.0:5030"],
  ["Verbose", "reseek_network::distributed", "search request passed to 25 children"],
  ["Debug", "reseek_messaging::rooms", "joined room", "post-rock"],
  ["Warning", "reseek_users::pictures", "picture larger than the limit, not kept", USERS[22]]
];

/**
 * The log records, oldest first, as the logs topic opens with. Stamped once, so the read and
 * the stream tell of the same records
 */
const BUFFER: Schemas["LogRecord"][] = Array.from({ length: 240 }, (_, i) => {
  const [level, context, message, subContext] = LINES[(i * 7) % LINES.length];
  return {
    timestamp: ago((240 - i) * 0.7),
    level,
    context,
    message,
    subContext: subContext ?? null
  };
});
export const logBuffer = () => BUFFER;

const LOG_FILES: Schemas["FilesystemFile"][] = Array.from({ length: 9 }, (_, i) => {
  const day = new Date(Date.parse(ago(i * 60 * 24))).toISOString().slice(0, 10);
  return {
    name: i === 0 ? "reseek.log" : `reseek.${day}.log`,
    fullName: i === 0 ? "reseek.log" : `reseek.${day}.log`,
    length: 180_000 + ((i * 977_531) % 4_000_000),
    attributes: "Normal",
    createdAt: ago(i * 60 * 24 + 60 * 24),
    modifiedAt: ago(i * 60 * 24)
  };
});

type Event = Schemas["EventRecord"];

/** The events, newest first */
const EVENTS: Event[] = (() => {
  const done = downloads().filter((t) => t.state === "Completed, Succeeded");
  const failed = downloads().filter(
    (t) => t.state === "Completed, Errored" || t.state === "Completed, TimedOut"
  );
  const sent = uploads().filter((t) => t.state === "Completed, Succeeded");
  const events: Omit<Event, "id" | "timestamp">[] = [
    ...done.map((transfer): Omit<Event, "id" | "timestamp"> => ({
      type: "DownloadFileComplete",
      data: {
        version: 1,
        transfer,
        remoteFilename: transfer.filename,
        localFilename: transfer.localPath ?? ""
      }
    })),
    ...failed.map((transfer): Omit<Event, "id" | "timestamp"> => ({
      type: "DownloadFileFailed",
      data: {
        version: 1,
        transfer,
        remoteFilename: transfer.filename,
        localFilename: null,
        reason: transfer.exception ?? "failed",
        stage: "download"
      }
    })),
    ...sent.map((transfer): Omit<Event, "id" | "timestamp"> => ({
      type: "UploadFileComplete",
      data: {
        version: 1,
        transfer,
        remoteFilename: transfer.filename,
        localFilename: `/srv/music/library/${transfer.filename.split(/[\\/]/).slice(-3).join("/")}`
      }
    })),
    ...ALBUMS.slice(0, 6).map((album, i): Omit<Event, "id" | "timestamp"> => ({
      type: "DownloadDirectoryComplete",
      data: {
        version: 1,
        username: USERS[i],
        remoteDirectoryName: remotePath(USERS[i], album),
        localDirectoryName: `/srv/reseek/downloads/${album.artist}/${album.title}`
      }
    })),
    {
      type: "LoginFailed",
      data: { version: 1, ip: address(66), provider: "local", reason: "wrong password" }
    },
    {
      type: "RelayAgentConnected",
      data: { version: 1, agent: "attic-nas", ipAddress: address(11) }
    },
    {
      type: "BuddyPresenceChanged",
      data: { version: 1, username: USERS[3], presence: "Online", previous: "Offline" }
    },
    {
      type: "UserBlocked",
      data: {
        version: 1,
        username: USERS[57],
        by: "local:reseek",
        scopes: ["uploads", "messages"],
        reason: "queued 4,000 files in a minute",
        expiresAt: null
      }
    },
    {
      type: "SoulseekClientDisconnected",
      data: { version: 1, message: "the server closed the connection", exception: null }
    }
  ];
  // spread over the hours in a mixed order, as events of every kind come in together
  const mixed = events.map((event, i) => ({ event, at: (i * 7_919) % events.length }));
  return mixed
    .toSorted((a, b) => a.at - b.at)
    .map(({ event }, i) => ({
      ...event,
      id: `7a6b5c4d-3e2f-4a1b-8c9d-${String(i).padStart(12, "0")}`,
      timestamp: ago(i * 9 + 1)
    })) as Event[];
})();

/** The blocks and unblocks of `username`, newest first */
export const blockEvents = (username: string) =>
  EVENTS.flatMap((e) =>
    (e.type === "UserBlocked" || e.type === "UserUnblocked") && e.data.username === username
      ? [e]
      : []
  );

/** The events a query picks, and how many it picks before the page is cut */
const picked = (query: URLSearchParams) => {
  const types = query.get("type")?.split(",");
  const username = query.get("username");
  return EVENTS.filter(
    (e) =>
      (!types || types.includes(e.type)) &&
      (!username || ("username" in e.data && e.data.username === username))
  );
};

export const logRoutes: Route[] = [
  get("/api/v0/logs/live", logBuffer),
  get("/api/v0/logs/files", () => LOG_FILES),
  bytes("get", "/api/v0/logs/files/{filename}", () => ({
    type: "text/plain; charset=utf-8",
    body: Buffer.from(
      logBuffer()
        .map((r) => `${r.timestamp} ${r.level.toUpperCase()} ${r.context}: ${r.message}`)
        .join("\n")
    )
  })),
  get("/api/v0/events", ({ query }) => {
    const found = picked(query);
    const offset = Number(query.get("offset") ?? 0);
    return {
      items: found.slice(offset, offset + Number(query.get("limit") ?? 50)),
      total: found.length
    };
  })
];
