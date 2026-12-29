/**
 * The dashboard's reports: the transfer history over any window, the busiest users and folders,
 * and the failures. The history is a made-up curve, busier in the evenings and at weekends
 */

import type { Schemas } from "../src/lib/api/client.ts";
import { ALBUMS, remotePath, USERS } from "./names.ts";
import { get, type Route } from "./router.ts";
import { downloads, isEnded, uploads } from "./transfers.ts";

type Direction = Schemas["TransferDirection"];
type Summary = Schemas["TransferSummary"];
type Summaries = Schemas["DirectionSummaries"];

const HOUR = 3_600_000;

/** How many transfers of `direction` finished in the hour starting at `at`, by the made-up curve */
const perHour = (at: number, direction: Direction) => {
  const hour = new Date(at).getUTCHours();
  const weekend = [0, 6].includes(new Date(at).getUTCDay()) ? 1.6 : 1;
  const evening = 1 + Math.sin(((hour - 13) / 24) * 2 * Math.PI);
  const drift = 1 + 0.5 * Math.sin(at / (HOUR * 24 * 9));
  // a fixed jitter per hour, so no two days look alike
  const hourNumber = Math.floor(at / HOUR);
  const jitter = 0.5 + ((hourNumber * 2_654_435_761) % 1_000) / 1_000;
  return (direction === "download" ? 2.2 : 3.1) * evening * weekend * drift * jitter;
};

const outcome = (count: number, bytesEach: number, speed: number): Summary => ({
  count: Math.round(count),
  totalBytes: Math.round(count * bytesEach),
  distinctUsers: Math.max(1, Math.round(Math.sqrt(count) * 1.7)),
  averageSpeed: speed,
  averageWait: 14 + (count % 40),
  averageDuration: Math.round(bytesEach / speed)
});

/** What finished of `direction` between `from` and `to`, by outcome */
const between = (from: number, to: number, direction: Direction): Summaries["upload"] => {
  let count = 0;
  for (let at = from; at < to; at += HOUR)
    count += perHour(at, direction) * Math.min(1, (to - at) / HOUR);
  if (count < 0.5) return {};
  const size = direction === "download" ? 34_000_000 : 21_000_000;
  const speed = direction === "download" ? 2_300_000 : 1_100_000;
  return {
    succeeded: outcome(count * 0.86, size, speed),
    canceled: outcome(count * 0.06, size * 0.4, speed),
    errored: outcome(count * 0.04, size * 0.3, speed * 0.6),
    timedOut: outcome(count * 0.03, 0, speed),
    rejected: outcome(count * 0.01, 0, speed)
  };
};

/** The window a query names: its start, no earlier than a year back, and its end */
const window = (query: URLSearchParams) => {
  const end = Date.parse(query.get("before") ?? new Date().toISOString());
  const start = Math.max(
    Date.parse(query.get("since") ?? "1970-01-01T00:00:00Z"),
    end - 365 * 24 * HOUR
  );
  return { start, end };
};

/** The page of `rows` a query's `offset` and `limit` ask for, with how many there are */
const page = <T>(rows: T[], query: URLSearchParams) => {
  const offset = Number(query.get("offset") ?? 0);
  return {
    items: rows.slice(offset, offset + Number(query.get("limit") ?? 50)),
    total: rows.length
  };
};

const summary = (query: URLSearchParams): Schemas["SummaryReport"] => {
  const { start, end } = window(query);
  return {
    download: between(start, end, "download"),
    upload: between(start, end, "upload"),
    distinctUsers: Math.min(USERS.length * 9, 40 + Math.round((end - start) / (HOUR * 6)))
  };
};

const histogram = (query: URLSearchParams): Record<string, Summaries> => {
  const { start, end } = window(query);
  const buckets = Number(query.get("buckets") ?? 60);
  const width = (end - start) / buckets;
  return Object.fromEntries(
    Array.from({ length: buckets }, (_, i) => {
      const from = start + i * width;
      return [
        new Date(from).toISOString(),
        {
          download: between(from, from + width, "download"),
          upload: between(from, from + width, "upload")
        }
      ];
    })
  );
};

const leaderboard = (query: URLSearchParams): Schemas["Page_LeaderboardEntry"] => {
  const { start, end } = window(query);
  const days = Math.max(1, (end - start) / (HOUR * 24));
  const up = query.get("direction") === "upload";
  const rows = USERS.map((username, i) => {
    const count = Math.round(((USERS.length - i) * (up ? 1.4 : 0.9) * days) / 6 + (i % 5));
    return {
      username,
      ...outcome(count, up ? 21_000_000 : 34_000_000, 300_000 + ((i * 611_953) % 8_000_000))
    };
  });
  const sort = query.get("sort") ?? "count";
  const key = (r: Schemas["LeaderboardEntry"]) =>
    sort === "totalBytes" ? r.totalBytes : sort === "averageSpeed" ? r.averageSpeed : r.count;
  return page(
    rows.toSorted((a, b) => key(b) - key(a)),
    query
  );
};

const directories = (query: URLSearchParams): Schemas["Page_DirectoryCount"] =>
  page(
    ALBUMS.map((album, i) => ({
      directory: remotePath(USERS[i], album),
      count: 60 - i * 3,
      distinctUsers: 14 - (i % 9)
    })),
    query
  );

const failed = (direction: string | null) =>
  (direction === "upload" ? uploads() : downloads()).filter(
    (t) => isEnded(t.state) && t.state !== "succeeded"
  );

const exceptions = (query: URLSearchParams): Schemas["Page_TransferExceptionDetail"] => {
  const asked = query.get("exception");
  const rows = failed(query.get("direction"))
    .filter((t) => !asked || t.exception === asked)
    .map((t) => ({
      id: t.id,
      username: t.username,
      direction: t.direction,
      filename: t.filename,
      size: t.size,
      state: t.state,
      exception: t.exception,
      bytesTransferred: t.bytesTransferred,
      averageSpeed: t.averageSpeed,
      requestedAt: t.requestedAt,
      enqueuedAt: t.enqueuedAt,
      startedAt: t.startedAt,
      endedAt: t.endedAt ?? t.requestedAt
    }));
  return page(rows, query);
};

const pareto = (direction: string | null): Schemas["ExceptionCount"][] => {
  const byException = Map.groupBy(failed(direction), (t) => t.exception ?? null);
  return [...byException].map(([exception, transfers]) => ({
    exception,
    // the list holds a few of each, the reports count a month of them
    count: transfers.length * 7,
    distinctUsers: new Set(transfers.map((t) => t.username)).size
  }));
};

const userReport = (username: string): Schemas["UserReport"] => {
  const of = (direction: Direction): Schemas["UserDirectionReport"] => {
    const theirs = (direction === "upload" ? uploads() : downloads()).filter(
      (t) => t.username === username
    );
    const done = theirs.filter((t) => t.state === "succeeded");
    const errored = theirs.filter((t) => t.state === "errored" || t.state === "timedOut");
    const cancelled = theirs.filter((t) => t.state === "canceled");
    return {
      summary: done.length
        ? { succeeded: outcome(done.length, done[0].size, done[0].averageSpeed || 1_000_000) }
        : {},
      statistics: {
        total: theirs.length,
        successful: done.length,
        errored: errored.length,
        canceled: cancelled.length
      },
      exceptions: pareto(direction).slice(0, errored.length ? 2 : 0)
    };
  };
  return { download: of("download"), upload: of("upload") };
};

export const telemetryRoutes: Route[] = [
  get("/api/v0/telemetry/reports/transfers/summary", ({ query }) => summary(query)),
  get("/api/v0/telemetry/reports/transfers/histogram", ({ query }) => histogram(query)),
  get("/api/v0/telemetry/reports/transfers/leaderboard", ({ query }) => leaderboard(query)),
  get("/api/v0/telemetry/reports/transfers/directories", ({ query }) => directories(query)),
  get("/api/v0/telemetry/reports/transfers/exceptions", ({ query }) => exceptions(query)),
  get("/api/v0/telemetry/reports/transfers/exceptions/pareto", ({ query }) =>
    page(pareto(query.get("direction")), query)
  ),
  get("/api/v0/telemetry/reports/transfers/users/{username}", ({ path }) =>
    userReport(path.username)
  )
];
