import { mount, unmount } from "svelte";
import { afterEach, describe, expect, it, vi } from "vitest";

import { live } from "#lib/live/live.svelte.js";
import { transfer } from "#lib/testing/fixtures.js";
import { flush } from "#lib/testing/flush.js";
import { connected } from "#lib/testing/live.js";

import ProfileTransfers from "./ProfileTransfers.svelte";

vi.mock("$app/navigation", () => ({ goto: vi.fn() }));

describe("a user's transfers", () => {
  afterEach(() => {
    live.stop();
    vi.unstubAllGlobals();
    document.body.innerHTML = "";
  });

  it("marks a listed transfer removed when it is removed", async () => {
    const t = transfer({ state: "Completed, Succeeded", endedAt: "2026-10-26T10:05:00Z" });
    const net = connected((url) =>
      url.pathname.endsWith("/users/alice/transfers") ? { items: [t], total: 1 } : undefined
    );
    const component = mount(ProfileTransfers, {
      target: document.body,
      props: { username: "alice", query: new URLSearchParams(), onquery: () => {} }
    });
    await flush();
    const row = () => document.querySelector("[role=rowgroup] [role=row]")!;
    expect(row().classList.contains("opacity-40")).toBe(false);
    net.frame("transfers.removed", { id: t.id, username: "alice", direction: "Download" });
    await flush();
    expect(row().classList.contains("opacity-40")).toBe(true);
    unmount(component);
  });

  it("asks the daemon for the page and the sort shown, so the sort covers every page", async () => {
    const net = connected((url) =>
      url.pathname.endsWith("/users/alice/transfers")
        ? { items: [transfer({ direction: "Upload" })], total: 300 }
        : undefined
    );
    const component = mount(ProfileTransfers, {
      target: document.body,
      props: {
        username: "alice",
        query: new URLSearchParams("direction=upload&page=3&per_page=25"),
        onquery: () => {}
      }
    });
    await flush();
    const asked = () =>
      net.requests.filter((r) => r.url.pathname.endsWith("/transfers")).at(-1)!.url.searchParams;
    expect(Object.fromEntries(asked())).toMatchObject({
      direction: "Upload",
      offset: "50",
      limit: "25"
    });
    const header = [...document.querySelectorAll("[role=columnheader] button")].find((b) =>
      b.textContent?.includes("Size")
    ) as HTMLElement;
    header.click();
    await flush();
    expect(Object.fromEntries(asked())).toMatchObject({ sort: "size", order: "asc" });
    unmount(component);
  });
});
