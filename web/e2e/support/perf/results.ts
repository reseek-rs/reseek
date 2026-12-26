import { mkdir, readFile, writeFile } from "node:fs/promises";
import { join } from "node:path";

import type { NetworkProfile, Repeat, RequestRecord } from "./network";

/** Where a run's results, profiles and traces go, beside the saved baseline: `just web-perf` says */
export const resultsDir = () => {
  const dir = process.env.PERF_RESULTS;
  if (!dir)
    throw new Error("PERF_RESULTS is not set: the perf scenarios run through `just web-perf`");
  return dir;
};

/** What one scenario measured */
export type Result = {
  name: string;
  /** how many times slower than this machine's the page's CPU ran */
  cpu: number;
  network: NetworkProfile;
  /** every figure by name: a name ending in `Ms` is a time, in `KB` or `MB` a size, else a count */
  numbers: Record<string, number>;
  requests: RequestRecord[];
  repeated: Repeat[];
};

/** A scenario's name as a file name */
export const slug = (name: string) =>
  name
    .toLowerCase()
    .replace(/[^a-z0-9]+/g, "-")
    .replace(/^-|-$/g, "");

/** Whether an error says a file is not there */
const missing = (error: unknown) =>
  error instanceof Error && "code" in error && error.code === "ENOENT";

/**
 * Adds `result` to the run's results, in place of one of the same name from before. The perf
 * project runs in one worker, so no two scenarios write at once
 */
export const record = async (result: Result) => {
  const path = join(resultsDir(), "results.json");
  let results: Result[] = [];
  try {
    // written by this function alone
    results = JSON.parse(await readFile(path, "utf8")) as Result[];
  } catch (error) {
    if (!missing(error)) throw error;
  }
  await mkdir(resultsDir(), { recursive: true });
  const rest = results.filter((r) => r.name !== result.name);
  await writeFile(path, `${JSON.stringify([...rest, result], null, 2)}\n`);
};
