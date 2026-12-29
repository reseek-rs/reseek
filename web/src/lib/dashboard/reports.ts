import { api, type Schemas } from "#lib/api/client.js";
import { call } from "#lib/request.js";
import { type Direction, FAILED_OUTCOMES } from "#lib/transfers/states.js";

export type Summaries = Schemas["DirectionSummaries"]["upload"];
/** A report's window, `since` included and `before` excluded, as the daemon takes it */
export type Window = { since: string; before: string };

/** The ranges the dashboard offers: how many days back, and how many buckets the chart has */
export const RANGES = [
  { label: "24h", days: 1, buckets: 24 },
  { label: "7d", days: 7, buckets: 84 },
  { label: "30d", days: 30, buckets: 60 },
  { label: "90d", days: 90, buckets: 90 },
  { label: "180d", days: 180, buckets: 90 },
  { label: "1y", days: 365, buckets: 100 },
  { label: "All", days: null, buckets: 100 }
] as const;

export type RangeLabel = (typeof RANGES)[number]["label"];

/** The window a range covers, ending `now`; All starts at the epoch */
export const windowOf = (label: RangeLabel, now = Date.now()): Window & { buckets: number } => {
  const range = RANGES.find((r) => r.label === label) ?? RANGES[2];
  return {
    since: new Date(range.days === null ? 0 : now - range.days * 86_400_000).toISOString(),
    before: new Date(now).toISOString(),
    buckets: range.buckets
  };
};

/** How many rows the dashboard's tables ask for */
export const TOP = 10;

/** The least time between two reloads of the reports that finished transfers ask for */
export const FINISHED_RELOAD_MS = 30_000;

/** How many transfers finished either way since the daemon started, by its live figures */
export const finishedOf = (metrics: Schemas["TransferMetrics"] | null): number | null =>
  metrics
    ? (["downloads", "uploads"] as const).reduce(
        (n, d) => n + metrics[d].completed.succeeded + metrics[d].completed.failed,
        0
      )
    : null;

/** The queries of the dashboard's reports, each as the daemon takes it */
const queries = {
  summary: (w: Window) => ({ since: w.since, before: w.before }),
  histogram: (w: Window, buckets: number) => ({ since: w.since, before: w.before, buckets }),
  leaderboard: (w: Window, direction: Direction, sort: Schemas["LeaderboardSort"] = "count") => ({
    direction,
    since: w.since,
    before: w.before,
    sort,
    order: "desc" as const,
    offset: 0,
    limit: TOP
  }),
  directories: (w: Window) => ({ since: w.since, before: w.before, offset: 0, limit: TOP }),
  failures: (w: Window, direction: Direction, error?: string) => ({
    direction,
    since: w.since,
    before: w.before,
    error,
    order: "desc" as const,
    offset: 0,
    limit: TOP
  }),
  failureCounts: (w: Window, direction: Direction) => ({
    direction,
    since: w.since,
    before: w.before,
    offset: 0,
    limit: TOP
  })
};

const base = "/api/v0/telemetry/reports/transfers";

/** The dashboard's report calls */
export const reports = {
  summary: (w: Window) =>
    call(() => api.GET(`${base}/summary`, { params: { query: queries.summary(w) } })),
  histogram: (w: Window, buckets: number) =>
    call(() => api.GET(`${base}/histogram`, { params: { query: queries.histogram(w, buckets) } })),
  leaderboard: (w: Window, direction: Direction, sort?: Schemas["LeaderboardSort"]) =>
    call(() =>
      api.GET(`${base}/leaderboard`, {
        params: { query: queries.leaderboard(w, direction, sort) }
      })
    ),
  directories: (w: Window) =>
    call(() => api.GET(`${base}/directories`, { params: { query: queries.directories(w) } })),
  failures: (w: Window, direction: Direction, error?: string) =>
    call(() =>
      api.GET(`${base}/failures`, { params: { query: queries.failures(w, direction, error) } })
    ),
  failureCounts: (w: Window, direction: Direction) =>
    call(() =>
      api.GET(`${base}/failures/counts`, {
        params: { query: queries.failureCounts(w, direction) }
      })
    )
};

/** How many transfers a direction's summaries hold, whatever their outcome */
export const sumCounts = (d: Summaries | undefined) =>
  Object.values(d ?? {}).reduce((n, s) => n + s.count, 0);
/** How many bytes a direction's summaries hold, whatever their outcome */
export const sumBytes = (d: Summaries | undefined) =>
  Object.values(d ?? {}).reduce((n, s) => n + s.totalBytes, 0);
/** How many of a direction's transfers failed */
const errorCount = (d: Summaries | undefined) =>
  FAILED_OUTCOMES.reduce((n, outcome) => n + (d?.[outcome]?.count ?? 0), 0);

/** One bucket of the history chart */
export type Point = {
  timestamp: number;
  uploadBytes: number;
  downloadBytes: number;
  uploadCount: number;
  downloadCount: number;
  uploadErrors: number;
  downloadErrors: number;
  uploadErrorRate: number;
  downloadErrorRate: number;
  uploadSpeed: number;
  downloadSpeed: number;
  uploadWait: number;
  shareRatio: number;
};

/** The chart's points from the histogram, oldest first */
export const chartData = (histogram: Record<string, Schemas["DirectionSummaries"]>): Point[] =>
  Object.entries(histogram)
    .map(([at, bucket]): Point => {
      const u = bucket.upload;
      const d = bucket.download;
      const uploadCount = sumCounts(u);
      const downloadCount = sumCounts(d);
      const uploadErrors = errorCount(u);
      const downloadErrors = errorCount(d);
      const uploadBytes = sumBytes(u);
      const downloadBytes = sumBytes(d);
      return {
        timestamp: Date.parse(at),
        uploadBytes,
        downloadBytes,
        uploadCount,
        downloadCount,
        uploadErrors,
        downloadErrors,
        uploadErrorRate: uploadCount ? (uploadErrors / uploadCount) * 100 : 0,
        downloadErrorRate: downloadCount ? (downloadErrors / downloadCount) * 100 : 0,
        uploadSpeed: u.succeeded?.averageSpeed ?? 0,
        downloadSpeed: d.succeeded?.averageSpeed ?? 0,
        uploadWait: u.succeeded?.averageWaitSeconds ?? 0,
        shareRatio: downloadBytes ? uploadBytes / downloadBytes : 0
      };
    })
    .toSorted((a, b) => a.timestamp - b.timestamp);

/** The four tiles: bytes and files moved by succeeded transfers, the ratio, the peers */
export const tiles = (summary: Schemas["SummaryReport"]) => {
  const down = summary.download.succeeded;
  const up = summary.upload.succeeded;
  const downloaded = down?.totalBytes ?? 0;
  const uploaded = up?.totalBytes ?? 0;
  return {
    downloaded,
    downloadedFiles: down?.count ?? 0,
    uploaded,
    uploadedFiles: up?.count ?? 0,
    ratio: downloaded ? uploaded / downloaded : null,
    peers: summary.distinctUsers
  };
};

/** The tone of a share ratio: good above two thirds, fair above a third, poor below */
export const ratioTone = (ratio: number | null) =>
  ratio === null ? "muted" : ratio > 0.66 ? "success" : ratio >= 0.33 ? "warning" : "danger";

/** The rows of both directions as one list, each with its direction, the top `n` by `rank` */
export const merged = <T>(
  upload: T[],
  download: T[],
  rank: (a: T, b: T) => number,
  n = TOP
): (T & { direction: Direction })[] =>
  [
    ...upload.map((r) => ({ ...r, direction: "upload" as const })),
    ...download.map((r) => ({ ...r, direction: "download" as const }))
  ]
    .toSorted(rank)
    .slice(0, n);

/** The last two parts of a directory path, either separator */
export const shortDirectory = (path: string) =>
  path.split(/[\\/]/).filter(Boolean).slice(-2).join("/");

/** How the transfers of one direction ended in the range: done, failed, or canceled here */
export type Outcome = { direction: string; succeeded: number; failed: number; canceled: number };

/** Each direction's finished transfers by how they ended, for the outcome bars */
export const outcomes = (summary: Schemas["SummaryReport"]): Outcome[] =>
  (
    [
      ["Downloads", summary.download],
      ["Uploads", summary.upload]
    ] as const
  ).map(([direction, d]) => ({
    direction,
    succeeded: d.succeeded?.count ?? 0,
    failed: errorCount(d),
    canceled: d.canceled?.count ?? 0
  }));
