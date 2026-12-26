import { mount, unmount } from "svelte";
import { afterEach, describe, expect, it, vi } from "vitest";

import { jobs } from "#lib/jobs/jobs.svelte.js";
import { live } from "#lib/live/live.svelte.js";
import { flush } from "#lib/testing/flush.js";
import { connected } from "#lib/testing/live.js";
import { fakeNetwork } from "#lib/testing/network.js";
import { box } from "#lib/testing/state.svelte.js";

import JobsPage from "./JobsPage.svelte";

vi.mock("$app/navigation", () => ({ goto: vi.fn() }));

const cleanup = {
  id: "00000000-0000-4000-8000-000000000001",
  kind: "maintenance",
  name: "Cleanup",
  starter: { kind: "schedule", name: "cleanup" },
  state: "ended",
  ending: "failed",
  error: "Events: the database is locked",
  summary: null,
  counts: { total: 9, succeeded: 8, failed: 1, canceled: 0, paused: 0 },
  progress: null,
  follows: null,
  pausable: false,
  createdAt: "2026-11-05T10:00:00Z",
  startedAt: "2026-11-05T10:00:00Z",
  endedAt: "2026-11-05T10:00:01Z"
};

describe("the Jobs page", () => {
  let page: ReturnType<typeof mount> | null = null;
  afterEach(() => {
    if (page) unmount(page);
    page = null;
    jobs.rows.clear();
    live.stop();
    vi.unstubAllGlobals();
    vi.restoreAllMocks();
    document.body.innerHTML = "";
  });

  it("opens a job a link names and brings it into view once the list has come", async () => {
    const scrolled = vi.fn();
    Element.prototype.scrollIntoView = scrolled;
    // the parts list draws the parts in view, so its box needs a height, which jsdom never lays out
    vi.spyOn(HTMLElement.prototype, "offsetHeight", "get").mockReturnValue(24);
    fakeNetwork((url) => {
      if (url.pathname.endsWith("/api/v0/jobs")) return { jobs: [cleanup] };
      if (url.pathname.endsWith("/api/v0/jobs/schedules")) return [];
      if (url.pathname.endsWith(`/api/v0/jobs/${cleanup.id}`))
        return { job: cleanup, parts: [{ name: "Events", state: "failed", error: "locked" }] };
      return undefined;
    });
    page = mount(JobsPage, {
      target: document.body,
      props: { query: new URLSearchParams(`job=${cleanup.id}`), onquery: () => {} }
    });
    await flush();
    await flush();
    const toggle = document.querySelector(`#job-${cleanup.id} button[aria-expanded]`);
    expect(toggle?.getAttribute("aria-expanded")).toBe("true");
    expect(scrolled).toHaveBeenCalledWith({ block: "center" });
    expect(document.body.textContent).toContain("locked");
  });

  it("keeps a job removed under its sender's open card until the card closes", async () => {
    const sent = { ...cleanup, starter: { kind: "user", name: "alice" } };
    const net = connected((url) => {
      if (url.pathname.endsWith("/api/v0/jobs")) return { jobs: [sent] };
      if (url.pathname.endsWith("/api/v0/jobs/schedules")) return [];
      return undefined;
    });
    page = mount(JobsPage, {
      target: document.body,
      props: { query: new URLSearchParams(), onquery: () => {} }
    });
    await flush();
    await flush();
    const row = () => document.querySelector(`#job-${cleanup.id}`);
    const name = row()!.querySelector<HTMLElement>("a")!;
    // the name's card, from the keys
    name.dispatchEvent(new KeyboardEvent("keydown", { key: " ", bubbles: true, cancelable: true }));
    await flush();
    expect(document.querySelector('[role="dialog"][aria-label="Profile of alice"]')).not.toBeNull();
    net.frame("jobs.removed", { ids: [cleanup.id] });
    await flush();
    expect(row()).not.toBeNull();
    document
      .querySelector('[role="dialog"]')!
      .dispatchEvent(
        new KeyboardEvent("keydown", { key: "Escape", bubbles: true, cancelable: true })
      );
    await flush();
    expect(row()).toBeNull();
  });

  it("reads the jobs again only once its sender's card has closed", async () => {
    const sent = { ...cleanup, starter: { kind: "user", name: "alice" } };
    const net = connected((url) => {
      if (url.pathname.endsWith("/api/v0/jobs")) return { jobs: [sent] };
      if (url.pathname.endsWith("/api/v0/jobs/schedules")) return [];
      return undefined;
    });
    page = mount(JobsPage, {
      target: document.body,
      props: { query: new URLSearchParams(), onquery: () => {} }
    });
    await flush();
    await flush();
    const reads = () => net.requests.filter((r) => r.url.pathname.endsWith("/api/v0/jobs")).length;
    const name = document.querySelector<HTMLElement>(`#job-${cleanup.id} a`)!;
    name.dispatchEvent(new KeyboardEvent("keydown", { key: " ", bubbles: true, cancelable: true }));
    await flush();
    expect(document.querySelector('[role="dialog"][aria-label="Profile of alice"]')).not.toBeNull();
    const before = reads();
    // the tab comes back into view, which reads the jobs again
    document.dispatchEvent(new Event("visibilitychange"));
    await flush();
    expect(reads()).toBe(before);
    document
      .querySelector('[role="dialog"]')!
      .dispatchEvent(
        new KeyboardEvent("keydown", { key: "Escape", bubbles: true, cancelable: true })
      );
    await flush();
    expect(reads()).toBe(before + 1);
  });

  it("keeps its filters in the address, and follows Back to an address without them", async () => {
    const scan = { ...cleanup, id: "00000000-0000-4000-8000-000000000002", kind: "scan" };
    fakeNetwork((url) => {
      if (url.pathname.endsWith("/api/v0/jobs")) return { jobs: [cleanup, scan] };
      if (url.pathname.endsWith("/api/v0/jobs/schedules")) return [];
      return undefined;
    });
    const query = box(new URLSearchParams("kind=maintenance"));
    page = mount(JobsPage, {
      target: document.body,
      props: {
        get query() {
          return query.value;
        },
        onquery: (next: URLSearchParams) => (query.value = next)
      }
    });
    await flush();
    await flush();
    const rows = () => [...document.querySelectorAll("li[id^=job-]")].map((r) => r.id);
    expect(rows()).toEqual([`job-${cleanup.id}`]);
    const chip = (name: string) =>
      [...document.querySelectorAll<HTMLButtonElement>("button[aria-pressed]")].find((b) =>
        b.textContent?.includes(name)
      )!;
    chip("Share scan").click();
    await flush();
    expect(query.value.get("kind")).toBe("maintenance,scan");
    expect(rows()).toHaveLength(2);
    query.value = new URLSearchParams();
    await flush();
    expect(chip("Maintenance").getAttribute("aria-pressed")).toBe("false");
  });
});
