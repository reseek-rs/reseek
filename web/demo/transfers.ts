/**
 * Downloads and uploads in every state, the running ones moving with the clock, and the figures
 * the shell sums from them
 */

import { transferId } from "../e2e/support/fakes.ts";
import type { Schemas } from "../src/lib/api/client.ts";
import { ago, elapsed } from "./clock.ts";
import {
  ALBUMS,
  type Album,
  albumFolder,
  remotePath,
  trackFile,
  trackSize,
  USERS
} from "./names.ts";
import { get, json, type Route } from "./router.ts";

type Transfer = Schemas["Transfer"];

/** A transfer in `state` has ended, however it went */
export const isEnded = (state: Transfer["state"]) =>
  !["requested", "queuedLocally", "queuedRemotely", "initializing", "inProgress"].includes(state);

/** A transfer in `state` waits to start, here or at the peer */
export const isWaiting = (state: Transfer["state"]) =>
  state === "requested" || state === "queuedLocally" || state === "queuedRemotely";
type State = Schemas["TransferState"];
type Direction = Schemas["TransferDirection"];

/** Where the downloads land */
export const DOWNLOADS = "/srv/reseek/downloads";
export const INCOMPLETE = "/srv/reseek/incomplete";

/** A running transfer: where it started and how fast it goes, in bytes per second */
type Motion = { from: number; speed: number };

/**
 * A transfer as made up, before the clock moves it; one waiting to be retried tries again every
 * `retryEvery` minutes, so its next attempt is always ahead
 */
type Made = Transfer & { motion?: Motion; retryEvery?: number };

/** How long a whole shelf of states is spread over, in minutes before the demo started */
const minutes = (n: number) => 5 + n * 13;

const FAILURES: Partial<Record<State, string>> = {
  errored: "the peer closed the connection after 3.1 MB",
  timedOut: "the peer did not connect back within 30 s",
  rejected: "File not shared.",
  aborted: "the file on disk changed while it was read"
};

/** One track of `album` with `username`, in `state`, the `n`th made so times spread out */
const made = (
  direction: Direction,
  username: string,
  album: Album,
  track: number,
  state: State,
  n: number,
  extra: Partial<Made> = {}
): Made => {
  const t = album.tracks[track];
  const filename = remotePath(username, album, t);
  const size = trackSize(album, t);
  const done = isEnded(state);
  const succeeded = state === "succeeded";
  const queued = isWaiting(state);
  const speed = 400_000 + ((n * 7919) % 2_600_000);
  return {
    id: transferId(direction, username, filename),
    jobId: null,
    username,
    direction,
    filename,
    size,
    state,
    requestedAt: ago(minutes(n) + 30),
    enqueuedAt: state === "requested" ? null : ago(minutes(n) + 29),
    startedAt: queued ? null : ago(minutes(n) + 2),
    endedAt: done ? ago(minutes(n)) : null,
    bytesTransferred: succeeded ? size : done ? Math.round(size * 0.37) : 0,
    averageSpeed: succeeded ? speed : 0,
    placeInQueue: null,
    exception: FAILURES[state] ?? null,
    attempts: direction === "upload" ? 0 : state === "errored" ? 3 : 1,
    nextAttemptAt: null,
    removed: false,
    elapsedTime: done && !queued ? Math.round((size / speed) * 1000) : null,
    percentComplete: succeeded ? 100 : done ? 37 : 0,
    remainingTime: null,
    localPath:
      succeeded && direction === "download"
        ? `${DOWNLOADS}/${album.artist}/${albumFolder(album)}/${trackFile(album, t)}`
        : null,
    paused: false,
    waitingForUser: false,
    stateHistory: null,
    ...extra
  };
};

/** Every track of `album` with `username`, each in the state `states` gives for its index */
const shelf = (
  direction: Direction,
  username: string,
  album: Album,
  states: (i: number) => State,
  extra: (i: number) => Partial<Made> = () => ({})
) =>
  album.tracks.map((_, i) => {
    const state = states(i);
    const motion =
      state === "inProgress"
        ? { from: ((i * 0.23 + album.year * 0.01) % 0.8) + 0.05, speed: 350_000 + i * 410_000 }
        : undefined;
    return made(direction, username, album, i, state, (album.year % 17) + i, {
      motion,
      ...extra(i)
    });
  });

const DOWNLOADED: Made[] = [
  ...shelf("download", USERS[0], ALBUMS[0], (i) =>
    i < 6 ? "succeeded" : i === 6 ? "inProgress" : "queuedRemotely"
  ).map((t, i) => (i > 6 ? { ...t, placeInQueue: i - 6 } : t)),
  ...shelf("download", USERS[2], ALBUMS[3], (i) => (i < 2 ? "inProgress" : "queuedLocally")),
  ...shelf("download", USERS[1], ALBUMS[1], (i) =>
    i === 0 ? "inProgress" : i === 1 ? "initializing" : i < 4 ? "requested" : "queuedRemotely"
  ).map((t, i) => (i >= 4 ? { ...t, placeInQueue: 40 + i } : t)),
  ...shelf(
    "download",
    USERS[10],
    ALBUMS[7],
    (i) => (i < 2 ? "errored" : i === 2 ? "timedOut" : "succeeded"),
    (i) => (i < 2 ? { retryEvery: i + 2 } : {})
  ),
  ...shelf(
    "download",
    USERS[4],
    ALBUMS[4],
    () => "queuedLocally",
    () => ({ waitingForUser: true, exception: "the user is offline" })
  ),
  ...shelf(
    "download",
    USERS[5],
    ALBUMS[8],
    (i) => (i < 3 ? "queuedLocally" : i === 3 ? "canceled" : "succeeded"),
    (i) => (i < 3 ? { paused: true, bytesTransferred: 1_200_000 * (i + 1) } : {})
  ),
  ...shelf("download", USERS[13], ALBUMS[14], (i) =>
    i === 0 ? "rejected" : i === 1 ? "aborted" : "succeeded"
  ),
  ...shelf("download", USERS[27], ALBUMS[12], () => "succeeded"),
  ...shelf("download", USERS[24], ALBUMS[10], (i) =>
    i < 9 ? "succeeded" : i === 9 ? "inProgress" : "queuedRemotely"
  ).map((t, i) => (i > 9 ? { ...t, placeInQueue: i - 9 } : t)),
  ...shelf("download", USERS[19], ALBUMS[16], () => "succeeded"),
  ...shelf("download", USERS[35], ALBUMS[18], (i) => (i < 4 ? "inProgress" : "queuedRemotely"))
];

const UPLOADED: Made[] = [
  ...shelf("upload", USERS[6], ALBUMS[5], (i) =>
    i < 3 ? "succeeded" : i === 3 ? "inProgress" : "queuedLocally"
  ),
  ...shelf("upload", USERS[8], ALBUMS[2], (i) =>
    i < 1 ? "inProgress" : i < 4 ? "succeeded" : "queuedLocally"
  ),
  ...shelf("upload", USERS[15], ALBUMS[19], (i) =>
    i % 4 === 0 ? "canceled" : i % 4 === 1 ? "errored" : "succeeded"
  ),
  ...shelf("upload", USERS[21], ALBUMS[9], (i) => (i < 2 ? "inProgress" : "queuedLocally")),
  ...shelf("upload", USERS[30], ALBUMS[6], () => "succeeded"),
  ...shelf("upload", USERS[44], ALBUMS[11], (i) =>
    i === 0 ? "initializing" : i === 1 ? "requested" : "queuedLocally"
  ),
  ...shelf("upload", USERS[17], ALBUMS[17], (i) => (i < 5 ? "succeeded" : "timedOut"))
];

/** `t` as it is now: a running transfer moves on, coming round again once it is done */
const now = ({ motion, retryEvery, ...t }: Made): Transfer => {
  if (retryEvery) {
    const left = retryEvery - ((elapsed() / 60) % retryEvery);
    return { ...t, nextAttemptAt: new Date(Date.now() + left * 60_000).toISOString() };
  }
  if (!motion) return t;
  const span = t.size / motion.speed;
  const at = (motion.from * span + elapsed()) % span;
  const bytes = Math.round(at * motion.speed);
  // the speed wavers a little, as a real one does
  const speed = Math.round(motion.speed * (0.9 + 0.1 * Math.sin(elapsed() / 3 + motion.from * 9)));
  return {
    ...t,
    bytesTransferred: bytes,
    averageSpeed: speed,
    percentComplete: (bytes / t.size) * 100,
    elapsedTime: Math.round(at * 1000),
    remainingTime: Math.round(((t.size - bytes) / speed) * 1000)
  };
};

export const downloads = () => DOWNLOADED.map(now);
export const uploads = () => UPLOADED.map(now);

/** The transfers that move, as they are now */
export const moving = () => [...DOWNLOADED, ...UPLOADED].filter((t) => t.motion).map(now);

/** The list of `direction`'s transfers, by user and remote folder as the screens group them */
const listing = (transfers: Transfer[]): Schemas["UserResponse"][] => {
  const users = new Map<string, Map<string, Transfer[]>>();
  for (const t of transfers) {
    const folder = t.filename.slice(
      0,
      Math.max(t.filename.lastIndexOf("\\"), t.filename.lastIndexOf("/"))
    );
    const byFolder = users.get(t.username) ?? new Map<string, Transfer[]>();
    users.set(t.username, byFolder);
    byFolder.set(folder, [...(byFolder.get(folder) ?? []), t]);
  }
  return [...users].map(([username, folders]) => ({
    username,
    directories: [...folders].map(([directory, files]) => ({
      directory,
      fileCount: files.length,
      files
    }))
  }));
};

const sum = (values: number[]) => values.reduce((a, b) => a + b, 0);

const figures = (transfers: Transfer[]): Schemas["DirectionMetrics"] => {
  const running = transfers.filter((t) => t.state === "inProgress");
  const waiting = transfers.filter((t) => !isEnded(t.state) && t.state !== "inProgress");
  const total = sum(running.map((t) => t.averageSpeed));
  return {
    completed: {
      bytes: sum(transfers.filter((t) => t.state === "succeeded").map((t) => t.size)),
      succeeded: transfers.filter((t) => t.state === "succeeded").length,
      failed: transfers.filter((t) => isEnded(t.state) && t.state !== "succeeded").length
    },
    inProgress: {
      files: running.length,
      users: new Set(running.map((t) => t.username)).size,
      totalSpeed: total,
      averageSpeed: running.length ? total / running.length : 0
    },
    queued: {
      files: waiting.length,
      users: new Set(waiting.map((t) => t.username)).size,
      bytes: sum(waiting.map((t) => t.size))
    }
  };
};

/** The transfer figures, as they are now */
export const metrics = (): Schemas["TransferMetrics"] => ({
  downloads: figures(downloads()),
  uploads: figures(uploads())
});

/** The order of the downloads waiting here */
const queue = (): Schemas["DownloadQueue"] => ({
  ids: DOWNLOADED.filter((t) => t.state === "queuedLocally").map((t) => t.id)
});

/** The states `t` went through, as the details ask for */
const history = (t: Transfer): Schemas["TransferStateChange"][] => {
  const steps: Schemas["TransferStateChange"][] = [{ state: "requested", at: t.requestedAt }];
  if (t.enqueuedAt) steps.push({ state: "queuedRemotely", at: t.enqueuedAt });
  if (t.startedAt) steps.push({ state: "initializing", at: t.startedAt });
  if (t.startedAt) steps.push({ state: "inProgress", at: t.startedAt });
  if (t.endedAt) steps.push({ state: t.state, at: t.endedAt });
  return steps;
};

/** The transfer `id`, the first of the list when the demo has no such one */
const one = (list: Transfer[], id: string, withHistory: boolean): Transfer => {
  const t = list.find((x) => x.id === id) ?? list[0];
  return withHistory ? { ...t, stateHistory: history(t) } : t;
};

const usage = (used: number, limit: number | null) => ({ used, limit });

export const transferRoutes: Route[] = [
  get("/api/v0/transfers/downloads", () => listing(downloads())),
  get("/api/v0/transfers/uploads", () => listing(uploads())),
  get("/api/v0/transfers/downloads/queue", queue),
  json("post", "/api/v0/transfers/downloads/queue", queue),
  get("/api/v0/transfers/downloads/{username}/{id}", ({ path, query }) =>
    one(downloads(), path.id, query.get("includeHistory") === "true")
  ),
  get("/api/v0/transfers/uploads/{username}/{id}", ({ path, query }) =>
    one(uploads(), path.id, query.get("includeHistory") === "true")
  ),
  get("/api/v0/transfers/downloads/{username}/{id}/position", ({ path }) => ({
    position: DOWNLOADED.find((t) => t.id === path.id)?.placeInQueue ?? null
  })),
  get("/api/v0/transfers/uploads/{username}/{id}/why", ({ path }) => ({
    globalSlots: 4,
    globalSlotsUsed: 4,
    group: "default",
    groupSlots: 2,
    groupSlotsUsed: 2,
    position:
      UPLOADED.filter((t) => t.state === "queuedLocally").findIndex((t) => t.id === path.id) + 1,
    userActive: 1,
    limits: {
      queued: { files: usage(9, 500), bytes: usage(310_000_000, 10_000_000_000) },
      daily: { files: usage(41, null), bytes: usage(1_900_000_000, null), failures: usage(2, 20) },
      weekly: { files: usage(212, null), bytes: usage(9_400_000_000, null) }
    }
  })),
  json("post", "/api/v0/transfers/downloads/bulk", ({ body }) => ({ ok: body.ids, failed: [] })),
  json("post", "/api/v0/transfers/uploads/bulk", ({ body }) => ({ ok: body.ids, failed: [] })),
  json("post", "/api/v0/transfers/downloads/jobs", ({ body }) => ({
    id: "0b7c3f9e-5d2a-4e61-9a8f-2c4d6e8f0a1b",
    groups: body.groups.map((group) => ({
      username: group.username,
      error: null,
      failures: [],
      enqueued: group.files.map((file) => ({
        ...made("download", group.username, ALBUMS[0], 0, "queuedLocally", 0),
        id: transferId("download", group.username, file.filename),
        filename: file.filename,
        size: file.size ?? 0,
        requestedAt: new Date().toISOString()
      }))
    }))
  })),
  json("post", "/api/v0/transfers/uploads/{username}", ({ body }) => ({
    queued: body.files,
    alreadySending: [],
    failed: []
  })),
  get("/api/v0/telemetry/transfers", metrics)
];
