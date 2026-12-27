import { mount, unmount } from "svelte";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import type { Schemas } from "#lib/api/client.js";
import { live } from "#lib/live/live.svelte.js";
import { searches } from "#lib/search/searches.svelte.js";
import { session } from "#lib/session.svelte.js";
import { search } from "#lib/testing/fixtures.js";
import { flushFaked } from "#lib/testing/flush.js";
import { press } from "#lib/testing/keys.js";
import { fakeNetwork } from "#lib/testing/network.js";

import SearchList from "./SearchList.svelte";

/** A search named after `id`, started `minute` minutes past ten */
const listed = (id: string, minute: number, fields: Partial<Schemas["Search"]> = {}) =>
  search({
    id,
    searchText: `search ${id}`,
    startedAt: `2026-10-26T10:${String(minute).padStart(2, "0")}:00Z`,
    ...fields
  });

describe("the searches list", () => {
  let component: ReturnType<typeof mount> | null = null;

  beforeEach(() => {
    vi.useFakeTimers();
    session.principal = { name: "me", role: "Administrator" } as never;
  });
  afterEach(() => {
    if (component) unmount(component);
    component = null;
    live.stop();
    searches.clear();
    session.principal = null;
    vi.useRealTimers();
    vi.unstubAllGlobals();
    document.body.innerHTML = "";
  });

  it("keeps its rows and a text selection in them through frames and a reload", async () => {
    let stored = [listed("a", 1), listed("b", 2)];
    const net = fakeNetwork((url) =>
      url.pathname.endsWith("/api/v0/searches") ? stored : undefined
    );
    live.start();
    component = mount(SearchList, { target: document.body });
    await flushFaked();
    const row = (id: string) =>
      document.querySelector<HTMLElement>(`[role="row"][data-id="${id}"]`);
    const [a, b] = [row("a")!, row("b")!];
    const link = a.querySelector("a")!;
    document.getSelection()!.selectAllChildren(link);

    net.frame("search.update", listed("a", 1, { fileCount: 5, responseCount: 1 }));
    net.frame("search.update", listed("a", 1, { fileCount: 9, responseCount: 2 }));
    await flushFaked();
    stored = [listed("a", 1, { fileCount: 9 }), listed("b", 2), listed("c", 3)];
    await searches.load();
    await flushFaked();

    expect(row("a")).toBe(a);
    expect(row("b")).toBe(b);
    expect(row("c")).not.toBeNull();
    expect(a.textContent).toContain("9");
    const selection = document.getSelection()!;
    expect(selection.anchorNode?.isConnected).toBe(true);
    expect(selection.toString()).toBe("search a");
  });

  it("deletes the finished searches of a selection and leaves one still running", async () => {
    const done = { state: "Completed, TimedOut" } as const;
    fakeNetwork((url) =>
      url.pathname.endsWith("/api/v0/searches")
        ? [listed("a", 1, done), listed("b", 2, done), listed("c", 3)]
        : undefined
    );
    component = mount(SearchList, { target: document.body });
    await flushFaked();
    const row = (id: string) => document.querySelector(`[role="row"][data-id="${id}"]`);
    for (const id of ["a", "c"]) {
      row(id)!.querySelector<HTMLElement>('[role="checkbox"]')!.click();
      await flushFaked();
    }
    const bar = document.querySelector<HTMLElement>('[aria-label="Selected searches"]')!;
    const press = (label: string) =>
      [...bar.querySelectorAll("button")].find((b) => b.textContent?.trim() === label);
    expect(press("Stop")).toBeDefined();
    press("Delete")!.click();
    await flushFaked();

    expect(row("a")).toBeNull();
    expect(row("b")).not.toBeNull();
    expect(row("c")).not.toBeNull();
    expect(searches.hidden.has("a")).toBe(true);
    expect(searches.hidden.has("c")).toBe(false);
  });

  it("deletes the focused finished search on Delete and leaves a running one", async () => {
    const done = { state: "Completed, TimedOut" } as const;
    fakeNetwork((url) =>
      url.pathname.endsWith("/api/v0/searches") ? [listed("a", 1, done), listed("b", 2)] : undefined
    );
    component = mount(SearchList, { target: document.body });
    await flushFaked();
    const grid = document.querySelector('[role="grid"]')!;
    // the newest search, still running, is first
    press(grid, "ArrowDown");
    press(grid, "Delete");
    press(grid, "ArrowDown");
    press(grid, "Delete");
    await flushFaked();

    expect(searches.hidden.has("b")).toBe(false);
    expect(searches.hidden.has("a")).toBe(true);
  });
});
