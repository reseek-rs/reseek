/** Jobs of every kind and state, and the schedules that start some of them */

import type { Schemas } from "../src/lib/api/client.ts";
import { ago, ahead } from "./clock.ts";
import { ALBUMS, USERS } from "./names.ts";
import { get, json, type Route } from "./router.ts";

type Job = Schemas["Job"];

const id = (n: number) => `5e1d2c3b-4a59-4687-9a0b-${String(n).padStart(12, "0")}`;

const counts = (total: number, succeeded: number, failed = 0, canceled = 0, paused = 0) => ({
  total,
  succeeded,
  failed,
  canceled,
  paused
});

const job = (n: number, rest: Partial<Job> & Pick<Job, "kind" | "name" | "state">): Job => ({
  id: id(n),
  counts: counts(0, 0),
  createdAt: ago(n * 23 + 4),
  startedAt: rest.state === "queued" ? null : ago(n * 23 + 3),
  endedAt: rest.state === "ended" ? ago(n * 23) : null,
  ending: null,
  error: null,
  follows: null,
  pausable: rest.kind === "download" || rest.kind === "analysis",
  progress: null,
  starter: { kind: "you", name: null },
  summary: null,
  ...rest
});

const JOBS: Job[] = [
  job(0, {
    kind: "download",
    name: `${ALBUMS[0].artist} - ${ALBUMS[0].title}`,
    state: "running",
    counts: counts(11, 6),
    progress: 0.55
  }),
  job(1, {
    kind: "analysis",
    name: "Analysis of 24 files",
    state: "running",
    counts: counts(24, 9),
    progress: 0.375,
    starter: { kind: "download", name: null }
  }),
  job(2, {
    kind: "download",
    name: `${ALBUMS[8].artist} - ${ALBUMS[8].title}`,
    state: "paused",
    counts: counts(10, 6, 0, 1, 3)
  }),
  job(3, {
    kind: "scan",
    name: "Share rescan",
    state: "ended",
    ending: "succeeded",
    counts: counts(1, 1),
    starter: { kind: "schedule", name: "share-rescan" },
    summary: "18,406 files in 1,284 folders, 37 new"
  }),
  job(4, {
    kind: "download",
    name: `${ALBUMS[7].artist} - ${ALBUMS[7].title}`,
    state: "ended",
    ending: "finished_with_failures",
    counts: counts(6, 3, 3),
    summary: "3 of 6 files, 3 failed"
  }),
  job(5, {
    kind: "maintenance",
    name: "Cleanup",
    state: "ended",
    ending: "succeeded",
    counts: counts(1, 1),
    starter: { kind: "schedule", name: "cleanup" },
    summary: "Removed 212 finished transfers and 3,410 events"
  }),
  job(6, {
    kind: "maintenance",
    name: "Database vacuum",
    state: "ended",
    ending: "failed",
    counts: counts(1, 0, 1),
    error: "database is locked",
    starter: { kind: "schedule", name: "vacuum" }
  }),
  job(7, {
    kind: "download",
    name: `${ALBUMS[12].artist} - ${ALBUMS[12].title}`,
    state: "ended",
    ending: "succeeded",
    counts: counts(14, 14),
    summary: "14 files, 312 MB"
  }),
  job(8, {
    kind: "analysis",
    name: "Analysis of 3 files",
    state: "ended",
    ending: "canceled",
    counts: counts(3, 1, 0, 2),
    starter: { kind: "user", name: "reseek" }
  }),
  job(9, {
    kind: "download",
    name: `${ALBUMS[18].artist} - ${ALBUMS[18].title}`,
    state: "queued",
    counts: counts(10, 0),
    starter: { kind: "watcher", name: null }
  }),
  ...Array.from({ length: 18 }, (_, i) =>
    job(10 + i, {
      kind: i % 3 === 0 ? "scan" : "download",
      name:
        i % 3 === 0
          ? "Share rescan"
          : `${ALBUMS[(i * 3) % ALBUMS.length].artist} - ${ALBUMS[(i * 3) % ALBUMS.length].title}`,
      state: "ended",
      ending: i % 7 === 4 ? "finished_with_failures" : "succeeded",
      counts:
        i % 3 === 0
          ? counts(1, 1)
          : counts(9 + (i % 4), 9 + (i % 4) - (i % 7 === 4 ? 2 : 0), i % 7 === 4 ? 2 : 0),
      starter:
        i % 3 === 0 ? { kind: "schedule", name: "share-rescan" } : { kind: "you", name: null }
    })
  )
];

const detail = (j: Job): Schemas["JobDetail"] => ({
  job: j,
  parts:
    j.kind === "download"
      ? ALBUMS[0].tracks.slice(0, j.counts.total || 6).map((t, i) => ({
          name: `${String(t.number).padStart(2, "0")} - ${t.title}.flac`,
          username: USERS[0],
          transferId: null,
          state:
            i < j.counts.succeeded ? "succeeded" : i === j.counts.succeeded ? "running" : "waiting",
          error: null
        }))
      : [{ name: j.name, state: j.state === "ended" ? "succeeded" : "running", error: j.error }]
});

/** The schedules, as the jobs topic sends them */
export const schedules = (): Schemas["JobSchedule"][] => [
  {
    name: "share-rescan",
    title: "Share rescan",
    description: "Finds changes in the shared folders",
    every: "12h",
    option: "shares.cache.retention",
    lastRunAt: ago(69),
    lastEndedAt: ago(66),
    lastEnding: "succeeded",
    lastSummary: "18,406 files in 1,284 folders, 37 new",
    lastJobId: id(3),
    nextRunAt: ahead(651),
    runnable: true,
    running: false,
    note: null,
    lastError: null
  },
  {
    name: "cleanup",
    title: "Cleanup",
    description: "Deletes old data, as set in Retention",
    every: "5m",
    option: "schedules.cleanup",
    lastRunAt: ago(4),
    lastEndedAt: ago(4),
    lastEnding: "succeeded",
    lastSummary: "Removed 212 finished transfers and 3,410 events",
    lastJobId: id(5),
    nextRunAt: ahead(1),
    runnable: true,
    running: false
  },
  {
    name: "vacuum",
    title: "Database vacuum",
    description: "Frees unused space in the databases",
    every: "7d",
    option: "schedules.vacuum",
    lastRunAt: ago(142),
    lastEndedAt: ago(142),
    lastEnding: "failed",
    lastError: "database is locked",
    lastJobId: id(6),
    nextRunAt: ahead(60 * 24 * 6),
    runnable: true,
    running: false
  },
  {
    name: "release-check",
    title: "Release check",
    description: "Checks for a new version of reseek",
    every: "1d",
    option: "schedules.release_check",
    lastRunAt: ago(300),
    lastEndedAt: ago(300),
    lastEnding: "succeeded",
    lastSummary: "0.1.2 is available",
    nextRunAt: ahead(60 * 19),
    runnable: true,
    running: false
  },
  {
    name: "country-database",
    title: "Country database",
    description: "Updates the database of countries by address",
    every: "1month",
    option: null,
    lastRunAt: ago(60 * 24 * 9),
    lastEndedAt: ago(60 * 24 * 9),
    lastEnding: "succeeded",
    nextRunAt: ahead(60 * 24 * 21),
    runnable: true,
    running: false
  },
  {
    name: "wishlist",
    title: "Wishlist",
    description: "Searches for the next wishlist item",
    every: "10m",
    option: null,
    lastRunAt: ago(1),
    lastEnding: null,
    nextRunAt: ahead(9),
    runnable: true,
    running: true,
    note: "Set by the Soulseek server"
  }
];

export const jobRoutes: Route[] = [
  get("/api/v0/jobs", () => ({ jobs: JOBS })),
  get("/api/v0/jobs/schedules", schedules),
  get("/api/v0/jobs/{id}", ({ path }) => detail(JOBS.find((j) => j.id === path.id) ?? JOBS[0])),
  json("post", "/api/v0/jobs/{id}/run-again", ({ path }) => ({ id: path.id }))
];
