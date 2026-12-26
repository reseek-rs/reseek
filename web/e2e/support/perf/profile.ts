import { mkdir, writeFile } from "node:fs/promises";
import { join } from "node:path";

import type { CDPSession, Page } from "@playwright/test";

import { resultsDir, slug } from "./results";

/**
 * With PERF_PROFILE=1, profiles the page's CPU and traces the browser until `stop`, which writes
 * `<scenario>.cpuprofile` and `<scenario>.trace.json` for DevTools or Perfetto. Else does nothing
 */
export const profile = async (page: Page, cdp: CDPSession, scenario: string) => {
  if (process.env.PERF_PROFILE !== "1") return { stop: async () => {} };
  const browser = page.context().browser();
  if (!browser) throw new Error("the page has no browser to trace");
  await mkdir(resultsDir(), { recursive: true });
  const base = join(resultsDir(), slug(scenario));
  await browser.startTracing(page, { path: `${base}.trace.json` });
  await cdp.send("Profiler.enable");
  await cdp.send("Profiler.start");
  return {
    stop: async () => {
      const { profile } = await cdp.send("Profiler.stop");
      await writeFile(`${base}.cpuprofile`, JSON.stringify(profile));
      await browser.stopTracing();
    }
  };
};
