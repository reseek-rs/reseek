import { flushSync, mount, unmount } from "svelte";
import { afterEach, describe, expect, it, vi } from "vitest";

import { app } from "#lib/app.svelte.js";
import { dashboardPrefs } from "#lib/dashboard/prefs.svelte.js";
import { live } from "#lib/live/live.svelte.js";
import { flush } from "#lib/testing/flush.js";
import { fakeNetwork } from "#lib/testing/network.js";

import Dashboard from "./Dashboard.svelte";

vi.mock("$app/navigation", () => ({ goto: vi.fn() }));

const summary = (count: number, totalBytes: number) => ({
  count,
  totalBytes,
  distinctUsers: 2,
  averageSpeed: 2048,
  averageWaitSeconds: 1,
  averageDurationSeconds: 4
});

/** An empty answer: a page for the reports that list, an empty list for any other read */
const nothing = (url: URL) =>
  url.pathname.includes("/telemetry/reports/") ? { items: [], total: 0 } : [];

describe("the dashboard", () => {
  let component: ReturnType<typeof mount> | null = null;
  afterEach(() => {
    if (component) unmount(component);
    component = null;
    live.stop();
    app.state = null;
    app.metrics = null;
    // the chart's choices are kept in this browser, past the test that made them
    Object.assign(dashboardPrefs, { range: "30d", view: "size", hidden: [] });
    vi.unstubAllGlobals();
    vi.useRealTimers();
    document.body.innerHTML = "";
  });

  /**
   * Moves the clock on a second. A reload reads up to the time it runs, and one at the same
   * millisecond as the last reads nothing new
   */
  const later = () => {
    vi.useFakeTimers({ toFake: ["Date"] });
    vi.setSystemTime(Date.now() + 1_000);
  };

  it("keeps the last direction on in the chart, and the choice", async () => {
    app.state = {
      server: { state: "loggedIn", listen: { port: 2234, reachable: "unknown" } },
      user: { username: "me" },
      shares: { files: 0, directories: 0, scanning: false, scanPending: false }
    } as never;
    fakeNetwork((url) => {
      if (url.pathname.endsWith("/summary")) return { download: {}, upload: {}, distinctUsers: 0 };
      if (url.pathname.endsWith("/histogram")) {
        return {
          "2026-10-26T10:00:00Z": {
            download: { succeeded: summary(1, 100) },
            upload: { succeeded: summary(2, 400) }
          }
        };
      }
      return nothing(url);
    });
    component = mount(Dashboard, { target: document.body });
    await flush();
    const chart = () =>
      document.querySelector('[role=img][aria-label^="Transfers over time"]')!.ariaLabel;
    const press = (label: string) => {
      [...document.querySelectorAll<HTMLElement>("button")]
        .find((b) => b.textContent?.trim() === label)!
        .click();
      flushSync();
    };
    press("Upload");
    expect(chart()).toMatch(/: Download size [^;]*$/);
    press("Download");
    expect(chart()).toMatch(/: Download size [^;]*$/);
    expect(dashboardPrefs.hidden).toEqual(["upload"]);
  });

  it("keeps the leaderboard's column through a reload and starts a new range at Count", async () => {
    app.state = {
      server: { state: "loggedIn", listen: { port: 2234, reachable: "unknown" } },
      user: { username: "me" },
      shares: { files: 0, directories: 0, scanning: false, scanPending: false }
    } as never;
    const net = fakeNetwork((url) => {
      if (url.pathname.endsWith("/summary")) return { download: {}, upload: {}, distinctUsers: 0 };
      return url.pathname.endsWith("/histogram") ? {} : nothing(url);
    });
    component = mount(Dashboard, { target: document.body });
    await flush();
    const sorts = () =>
      net.requests
        .filter((r) => r.url.pathname.endsWith("/leaderboard"))
        .map((r) => r.url.searchParams.get("sort"));
    const button = (label: string) =>
      [...document.querySelectorAll<HTMLElement>("button:not([role=radio])")].find(
        (b) => b.textContent?.trim() === label
      )!;
    button("Size").click();
    await flush();
    expect(sorts().slice(-2)).toEqual(["totalBytes", "totalBytes"]);
    // a background reload a moment later reads the same range again
    const asked = sorts().length;
    later();
    document.dispatchEvent(new Event("visibilitychange"));
    await flush();
    expect(sorts().length).toBe(asked + 2);
    expect(sorts().slice(-2)).toEqual(["totalBytes", "totalBytes"]);
    document
      .querySelector<HTMLElement>('[aria-label="Time range"] [role=radio]:nth-child(2)')!
      .click();
    await flush();
    expect(sorts().slice(-2)).toEqual(["count", "count"]);
  });

  it("counts what moves now from the live figures and reloads the reports as transfers finish", async () => {
    app.state = {
      server: { state: "loggedIn", listen: { port: 2234, reachable: "yes" } },
      user: { username: "me" },
      shares: { files: 0, directories: 0, scanning: false, scanPending: false }
    } as never;
    const direction = (active: number, queued: number, finished: number) => ({
      inProgress: { files: active, users: 1, averageSpeed: 1024, totalSpeed: 2048 * active },
      queued: { files: queued, users: 1, bytes: 0 },
      completed: { succeeded: finished, failed: 0, bytes: 0 }
    });
    app.metrics = { downloads: direction(2, 5, 1), uploads: direction(1, 0, 0) };
    const net = fakeNetwork((url) => {
      if (url.pathname.endsWith("/summary")) return { download: {}, upload: {}, distinctUsers: 0 };
      return url.pathname.endsWith("/histogram") ? {} : nothing(url);
    });
    component = mount(Dashboard, { target: document.body });
    await flush();
    const now = document
      .querySelector('[aria-label="Current activity"]')
      ?.textContent?.replace(/\s+/g, " ");
    expect(now).toContain("2 active5 queued 4 KB/s");
    expect(now).toContain("1 active0 queued 2 KB/s");
    const summaries = () => net.requests.filter((r) => r.url.pathname.endsWith("/summary")).length;
    const loaded = summaries();
    app.metrics = { downloads: direction(1, 5, 1), uploads: direction(1, 0, 0) };
    await flush();
    expect(summaries()).toBe(loaded);
    app.metrics = { downloads: direction(1, 5, 2), uploads: direction(1, 0, 0) };
    await flush();
    expect(summaries()).toBe(loaded + 1);
    app.metrics = { downloads: direction(1, 5, 3), uploads: direction(1, 0, 0) };
    await flush();
    expect(summaries()).toBe(loaded + 1);
  });

  it("reloads only once a name's card in the statistics has closed", async () => {
    app.state = {
      server: { state: "loggedIn", listen: { port: 2234, reachable: "unknown" } },
      user: { username: "me" },
      shares: { files: 0, directories: 0, scanning: false, scanPending: false }
    } as never;
    const finished = (succeeded: number) => ({
      downloads: {
        inProgress: { files: 0, users: 0, averageSpeed: 0, totalSpeed: 0 },
        queued: { files: 0, users: 0, bytes: 0 },
        completed: { succeeded, failed: 0, bytes: 0 }
      },
      uploads: {
        inProgress: { files: 0, users: 0, averageSpeed: 0, totalSpeed: 0 },
        queued: { files: 0, users: 0, bytes: 0 },
        completed: { succeeded: 0, failed: 0, bytes: 0 }
      }
    });
    app.metrics = finished(1) as never;
    const alice = { username: "alice", count: 3, totalBytes: 300, averageSpeed: 100 };
    const net = fakeNetwork((url) => {
      if (url.pathname.endsWith("/summary")) return { download: {}, upload: {}, distinctUsers: 0 };
      if (url.pathname.endsWith("/leaderboard")) return { items: [alice], total: 1 };
      return url.pathname.endsWith("/histogram") ? {} : nothing(url);
    });
    component = mount(Dashboard, { target: document.body });
    await flush();
    const reads = () => net.requests.filter((r) => r.url.pathname.endsWith("/leaderboard")).length;
    const name = document.querySelector<HTMLElement>('[role="table"] a[href*="alice"]')!;
    name.dispatchEvent(new KeyboardEvent("keydown", { key: " ", bubbles: true, cancelable: true }));
    await flush();
    expect(document.querySelector('[role="dialog"][aria-label="Profile of alice"]')).not.toBeNull();
    const asked = reads();
    // a transfer finishes, which reloads the reports
    app.metrics = finished(2) as never;
    await flush();
    expect(reads()).toBe(asked);
    // the tab comes back into view a moment later, which reloads the reports
    later();
    document.dispatchEvent(new Event("visibilitychange"));
    await flush();
    expect(reads()).toBe(asked);
    document
      .querySelector('[role="dialog"]')!
      .dispatchEvent(
        new KeyboardEvent("keydown", { key: "Escape", bubbles: true, cancelable: true })
      );
    await flush();
    expect(reads()).toBe(asked + 2);
  });
});
