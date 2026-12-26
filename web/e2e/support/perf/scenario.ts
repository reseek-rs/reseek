import { type Page, test } from "@playwright/test";

import { drawnAfter, drawnOnLoad, type Marks } from "./drawn";
import { type NetworkProfile, recordRequests, repeats, shape } from "./network";
import { profile } from "./profile";
import { record } from "./results";
import { countFrames, longTasks, readWork, untilQuiet, workBetween } from "./work";

/** How many times slower than this machine's a scenario's CPU runs, unless it says otherwise */
const cpuRate = () => {
  const rate = Number(process.env.PERF_CPU ?? 4);
  if (!(rate >= 1)) throw new Error(`PERF_CPU is ${process.env.PERF_CPU}, not a rate of 1 or more`);
  return rate;
};

/**
 * For the scenarios that hold the page to sixty frames a second, a bound set for this machine's
 * own speed
 */
export const UNSLOWED = { cpu: 1 } as const;

type Options = { network?: NetworkProfile; cpu?: number };

/** What a scenario measures with. Every figure joins the scenario's result under `label` */
export type Probe = {
  /** The time from `act` to each mark being drawn, as `<label><Mark>Ms`. None may be drawn before */
  drawn: (label: string, marks: Marks, act: () => Promise<unknown>) => Promise<void>;
  /** The time from the start of a load of `url`, nothing cached, to each mark being drawn */
  load: (label: string, marks: Marks, url: string) => Promise<void>;
  /**
   * Runs `act` while the page draws 120 frames, and gives the main thread's work per frame, which
   * decides whether a frame is ready in time. `act` is told once the frames are counted
   */
  frames: (label: string, act: (counted: () => boolean) => Promise<unknown>) => Promise<number>;
  /** The main thread's work per second, and the frames drawn per second, over the next `ms` */
  during: (label: string, ms: number) => Promise<void>;
  /** How long from now the main thread keeps running tasks of over 50 ms, as `<label>QuietMs` */
  quiet: (label: string) => Promise<void>;
};

const capital = (name: string) => name.charAt(0).toUpperCase() + name.slice(1);

/**
 * Runs `run` on `page` with the CPU slowed and the connection shaped, and adds what it measured
 * to the run's results: what `run` asked of the probe, and over the whole of it the main thread's
 * work, its long tasks, the heap at the end, and every request with its bytes and the daemon's
 * stages. Gives the figures
 */
export const scenario = async (
  page: Page,
  name: string,
  run: (probe: Probe) => Promise<void>,
  { network = "loopback", cpu = cpuRate() }: Options = {}
) => {
  const cdp = await page.context().newCDPSession(page);
  await cdp.send("Performance.enable");
  await cdp.send("Emulation.setCPUThrottlingRate", { rate: cpu });
  const requests = await recordRequests(cdp);
  await shape(cdp, network);
  const profiling = await profile(page, cdp, name);
  const numbers: Record<string, number> = {};
  const put = (label: string, figures: Record<string, number>) => {
    for (const [figure, value] of Object.entries(figures)) {
      numbers[`${label}${capital(figure)}`] = Math.round(value * 100) / 100;
    }
  };
  /** where on the page's clock the scenario began: a load starts the clock again */
  let since = await page.evaluate(() => performance.now());
  const before = await readWork(cdp);

  await run({
    drawn: async (label, marks, act) => {
      const times = await drawnAfter(page, marks, act);
      for (const [mark, ms] of Object.entries(times)) put(label, { [`${mark}Ms`]: ms });
    },
    load: async (label, marks, url) => {
      const times = await drawnOnLoad(page, cdp, marks, url);
      since = 0;
      for (const [mark, ms] of Object.entries(times)) put(label, { [`${mark}Ms`]: ms });
    },
    frames: async (label, act) => {
      const from = await readWork(cdp);
      const { frames, counted } = countFrames(page, cdp);
      await act(counted);
      const { gaps, after } = await frames;
      const work = workBetween(from, after, gaps.length);
      put(label, {
        frameMs: gaps.reduce((a, b) => a + b, 0) / gaps.length,
        frameP95Ms: gaps[Math.floor(gaps.length * 0.95)] ?? 0,
        taskMsPerFrame: work.task,
        scriptMsPerFrame: work.script,
        layoutMsPerFrame: work.layout,
        styleMsPerFrame: work.style
      });
      return work.task;
    },
    during: async (label, ms) => {
      const from = await readWork(cdp);
      // the wait and the frame count are the page's own, so they span the same stretch
      const drawn = await page.evaluate(
        (span) =>
          new Promise<number>((done) => {
            let frames = 0;
            const end = performance.now() + span;
            const tick = (t: number) => {
              if (t >= end) return done(frames);
              frames += 1;
              requestAnimationFrame(tick);
            };
            requestAnimationFrame(tick);
          }),
        ms
      );
      const work = workBetween(from, await readWork(cdp), ms / 1000);
      put(label, {
        framesPerS: drawn / (ms / 1000),
        taskMsPerS: work.task,
        scriptMsPerS: work.script,
        layoutMsPerS: work.layout,
        styleMsPerS: work.style
      });
    },
    quiet: async (label) => put(label, { quietMs: await untilQuiet(page) })
  });

  const after = await readWork(cdp);
  const long = await longTasks(page, since);
  await profiling.stop();
  const made = requests.made();
  const repeated = repeats(made);
  const total = workBetween(before, after);
  Object.assign(numbers, {
    taskMs: Math.round(total.task),
    scriptMs: Math.round(total.script),
    layoutMs: Math.round(total.layout),
    styleMs: Math.round(total.style),
    longTasks: long.count,
    longestTaskMs: Math.round(long.longest),
    heapMB: Math.round(after.heap / 1024 ** 2),
    requests: made.length,
    wireKB: Math.round(made.reduce((sum, r) => sum + r.bytes, 0) / 1024),
    repeatedRequests: repeated.length
  });
  await cdp.detach();
  await record({ name, cpu, network, numbers, requests: made, repeated });
  test.info().annotations.push({
    type: name,
    description: Object.entries(numbers)
      .map(([figure, value]) => `${figure} ${value}`)
      .join(", ")
  });
  return numbers;
};
