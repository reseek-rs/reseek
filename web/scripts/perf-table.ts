/**
 * Prints what the perf scenarios measured, from the results directory `just web-perf` names: each
 * scenario's figures and, when a baseline is saved beside them, how far each moved from it. Under
 * the figures, the requests a scenario made more than once and the ones the daemon took longest
 * over, with the stages it timed
 */

import { readFile } from "node:fs/promises";
import { join } from "node:path";

type Stage = { name: string; ms: number };
type Request = { method: string; url: string; stages: Stage[] };
type Result = {
  name: string;
  numbers: Record<string, number>;
  requests: Request[];
  repeated: { request: string; count: number }[];
};

/** How many of a scenario's requests are listed with the daemon's stages */
const SLOWEST = 3;
/** How many of the requests a scenario repeated are listed, the most repeated first */
const REPEATS = 5;

const isObject = (value: unknown): value is Record<string, unknown> =>
  typeof value === "object" && value !== null && !Array.isArray(value);

/** The results in `text`, as far as the table reads them */
const parse = (text: string, path: string): Result[] => {
  const results: unknown = JSON.parse(text);
  const fits =
    Array.isArray(results) &&
    results.every(
      (r) =>
        isObject(r) &&
        typeof r.name === "string" &&
        isObject(r.numbers) &&
        Array.isArray(r.requests) &&
        Array.isArray(r.repeated)
    );
  if (!fits) throw new Error(`${path} is not a file of perf results`);
  // checked above as far as this script reads it, and written by the perf kit's `record`
  return results as Result[];
};

/** The results at `path`, or null when the file is not there */
const read = async (path: string): Promise<Result[] | null> => {
  try {
    return parse(await readFile(path, "utf8"), path);
  } catch (error) {
    if (error instanceof Error && "code" in error && error.code === "ENOENT") return null;
    throw error;
  }
};

const signed = (n: number) => `${n > 0 ? "+" : ""}${Number(n.toFixed(2))}`;

/** How far `now` is from `was`: the difference, and the share of `was` it is */
const change = (now: number, was: number | undefined) => {
  if (was === undefined) return "new";
  if (now === was) return "=";
  return was === 0
    ? signed(now - was)
    : `${signed(now - was)} (${signed(((now - was) / was) * 100)}%)`;
};

const daemonMs = (request: Request) => request.stages.reduce((sum, stage) => sum + stage.ms, 0);

/** The lines under a scenario's figures: what it asked for twice, and where the daemon's time went */
const notes = (result: Result): string[] => [
  ...result.repeated.slice(0, REPEATS).map(({ request, count }) => `    ${count}x ${request}`),
  ...(result.repeated.length > REPEATS
    ? [`    and ${result.repeated.length - REPEATS} more repeated`]
    : []),
  ...result.requests
    .filter((request) => request.stages.length > 0)
    .toSorted((a, b) => daemonMs(b) - daemonMs(a))
    .slice(0, SLOWEST)
    .map(
      (request) =>
        `    daemon ${Number(daemonMs(request).toFixed(1))} ms ${request.method} ${request.url}: ` +
        request.stages.map((stage) => `${stage.name} ${stage.ms}`).join(", ")
    )
];

const dir = process.argv[2];
if (!dir) throw new Error("usage: perf-table.ts <results directory>");
const results = await read(join(dir, "results.json"));
if (!results) throw new Error(`no results in ${dir}: run \`just web-perf\` first`);
const baseline = await read(join(dir, "baseline.json"));
const before = new Map(baseline?.map((result) => [result.name, result.numbers]));

const rows = results.flatMap((result) =>
  Object.entries(result.numbers).map(([figure, now], n) => ({
    scenario: n === 0 ? result.name : "",
    figure,
    now: String(now),
    was: String(before.get(result.name)?.[figure] ?? ""),
    change: baseline ? change(now, before.get(result.name)?.[figure]) : "",
    notes: n === Object.keys(result.numbers).length - 1 ? notes(result) : []
  }))
);
const width = (column: "scenario" | "figure" | "now" | "was", title: string) =>
  Math.max(title.length, ...rows.map((row) => row[column].length));
const widths = {
  scenario: width("scenario", "scenario"),
  figure: width("figure", "figure"),
  now: width("now", "now"),
  was: width("was", "baseline")
};
const line = (scenario: string, figure: string, now: string, was: string, moved: string) =>
  [
    scenario.padEnd(widths.scenario),
    figure.padEnd(widths.figure),
    now.padStart(widths.now),
    ...(baseline ? [was.padStart(widths.was), moved] : [])
  ]
    .join("  ")
    .trimEnd();

const out = [line("scenario", "figure", "now", "baseline", "change")];
for (const row of rows) {
  out.push(line(row.scenario, row.figure, row.now, row.was, row.change), ...row.notes);
}
process.stdout.write(`${out.join("\n")}\n`);
