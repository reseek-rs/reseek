import type { CDPSession, Page } from "@playwright/test";

declare global {
  interface Window {
    /** when each mark of a load was drawn, set before the document's own scripts run */
    __reseekDrawn?: Record<string, Promise<number>>;
  }
}

/** A name for each thing awaited, and the CSS selector of the element that shows it */
export type Marks = Record<string, string>;

/**
 * Runs in the page. For each selector, the time in ms until a frame with a visible match was
 * drawn, on the page's own clock: from the start of the document for a load, else from the first
 * key or pointer press after this call, or from this call when none comes first
 */
const watch = ({ selectors, load }: { selectors: Record<string, string>; load: boolean }) => {
  const LIMIT_MS = 20_000;
  const armed = performance.now();
  let start: number | null = load ? 0 : null;
  const pressed = (event: Event) => {
    start ??= event.timeStamp;
  };
  addEventListener("pointerdown", pressed, { capture: true, once: true });
  addEventListener("keydown", pressed, { capture: true, once: true });
  const shown = (selector: string) => document.querySelector(selector)?.checkVisibility() ?? false;
  const marks: Record<string, Promise<number>> = {};
  for (const [name, selector] of Object.entries(selectors)) {
    marks[name] = new Promise<number>((done, fail) => {
      if (!load && shown(selector)) {
        fail(new Error(`${selector} is drawn before the action it is timed from`));
        return;
      }
      const look = () => {
        if (performance.now() - armed > LIMIT_MS) {
          fail(new Error(`${selector} was not drawn within ${LIMIT_MS / 1000} s`));
        } else if (shown(selector)) {
          // a message posted from a frame's callback is taken once that frame is drawn
          const channel = new MessageChannel();
          channel.port1.onmessage = () => done(performance.now() - (start ?? armed));
          channel.port2.postMessage(null);
        } else requestAnimationFrame(look);
      };
      requestAnimationFrame(look);
    });
  }
  return marks;
};

/** Runs in the page: every mark's time, once all are drawn. Without `marks`, those of the load */
const settle = async (marks = window.__reseekDrawn) => {
  if (!marks) throw new Error("the load was not watched");
  const times: Record<string, number> = {};
  for (const [name, time] of Object.entries(marks)) times[name] = await time;
  return times;
};

/** The time from `act` to each mark being drawn, in ms. No mark may be drawn before `act` */
export const drawnAfter = async (page: Page, marks: Marks, act: () => Promise<unknown>) => {
  const watching = await page.evaluateHandle(watch, { selectors: marks, load: false });
  await act();
  const times = await watching.evaluate(settle);
  await watching.dispose();
  return times;
};

/**
 * The time from the start of a load of `url` in a fresh document, with nothing cached, to each
 * mark being drawn, in ms
 */
export const drawnOnLoad = async (page: Page, cdp: CDPSession, marks: Marks, url: string) => {
  // a goto from inside the app would only change the hash
  await page.goto("about:blank");
  await cdp.send("Network.clearBrowserCache");
  // the browser adds scripts to new documents only for a session that follows the page
  await cdp.send("Page.enable");
  // the page is handed the function as its source, as it has to hold it before any script runs
  const { identifier } = await cdp.send("Page.addScriptToEvaluateOnNewDocument", {
    source: `window.__reseekDrawn = (${watch.toString()})(${JSON.stringify({ selectors: marks, load: true })})`
  });
  await page.goto(url);
  const times = await page.evaluate(settle, undefined);
  await cdp.send("Page.removeScriptToEvaluateOnNewDocument", { identifier });
  return times;
};
