import type { CDPSession, Page } from "@playwright/test";

/** What the main thread has done since the page's process started, times in ms, the heap in bytes */
export type Work = { task: number; script: number; layout: number; style: number; heap: number };

/** The main thread's running totals, read from the browser */
export const readWork = async (cdp: CDPSession): Promise<Work> => {
  const { metrics } = await cdp.send("Performance.getMetrics");
  const value = (name: string) => {
    const metric = metrics.find((m) => m.name === name);
    if (!metric) throw new Error(`the browser reports no ${name}`);
    return metric.value;
  };
  return {
    task: value("TaskDuration") * 1000,
    script: value("ScriptDuration") * 1000,
    layout: value("LayoutDuration") * 1000,
    style: value("RecalcStyleDuration") * 1000,
    heap: value("JSHeapUsedSize")
  };
};

/** The work done between two readings, each time divided by `by` */
export const workBetween = (before: Work, after: Work, by = 1) => ({
  task: (after.task - before.task) / by,
  script: (after.script - before.script) / by,
  layout: (after.layout - before.layout) / by,
  style: (after.style - before.style) / by
});

/** How many frames a fling or a pan is measured over */
const FRAMES = 120;

/**
 * The gaps between the next `FRAMES` frames the page draws, with the work read as the last one
 * is drawn, so what `act` does after the frames are counted is left out
 */
export const countFrames = (page: Page, cdp: CDPSession) => {
  let counted = false;
  const frames = page
    .evaluate(
      (count) =>
        new Promise<number[]>((done) => {
          const times: number[] = [];
          const tick = (t: number) => {
            times.push(t);
            if (times.length <= count) requestAnimationFrame(tick);
            else done(times.slice(1).map((t, i) => t - times[i]));
          };
          requestAnimationFrame(tick);
        }),
      FRAMES
    )
    .then(async (gaps) => {
      counted = true;
      return { gaps: gaps.toSorted((a, b) => a - b), after: await readWork(cdp) };
    });
  return { frames, counted: () => counted };
};

/** How many tasks held the main thread for over 50 ms since `since`, and the longest, in ms */
export const longTasks = (page: Page, since: number) =>
  page.evaluate(
    (from) =>
      new Promise<{ count: number; longest: number }>((done) => {
        // the browser keeps the long tasks it saw, and hands them over on the first call
        const observer = new PerformanceObserver((list) => {
          const tasks = list.getEntries().filter((entry) => entry.startTime >= from);
          observer.disconnect();
          done({
            count: tasks.length,
            longest: tasks.reduce((longest, task) => Math.max(longest, task.duration), 0)
          });
        });
        observer.observe({ type: "longtask", buffered: true });
        // with no long task kept, the observer is never called
        setTimeout(() => {
          observer.disconnect();
          done({ count: 0, longest: 0 });
        }, 100);
      }),
    since
  );

/** How long the main thread has to go without a long task to count as quiet */
const QUIET_MS = 1_000;
/** How long the main thread is given to go quiet */
const QUIET_LIMIT_MS = 180_000;

/**
 * How long from now until the main thread's last task of over 50 ms before it goes quiet, in ms: 0
 * when it is quiet already. What a page still does after its content is drawn shows here
 */
export const untilQuiet = (page: Page) =>
  page.evaluate(
    ([quiet, limit]) =>
      new Promise<number>((done, fail) => {
        const start = performance.now();
        let busyUntil = start;
        const observer = new PerformanceObserver((list) => {
          for (const task of list.getEntries()) {
            busyUntil = Math.max(busyUntil, task.startTime + task.duration);
          }
        });
        observer.observe({ type: "longtask" });
        const look = () => {
          const now = performance.now();
          if (now - busyUntil < quiet && now - start < limit) return void setTimeout(look, 100);
          observer.disconnect();
          if (now - busyUntil >= quiet) done(busyUntil - start);
          else fail(new Error(`the main thread did not go quiet within ${limit / 1000} s`));
        };
        setTimeout(look, 100);
      }),
    [QUIET_MS, QUIET_LIMIT_MS] as const
  );
