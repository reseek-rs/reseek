import { mount, unmount } from "svelte";
import { afterEach, describe, expect, it, vi } from "vitest";

import { flush } from "#lib/testing/flush.js";
import { fakeNetwork } from "#lib/testing/network.js";

import ProfileActivity from "./ProfileActivity.svelte";

vi.mock("$app/navigation", () => ({ goto: vi.fn() }));

describe("a user's activity", () => {
  afterEach(() => {
    vi.unstubAllGlobals();
    document.body.innerHTML = "";
  });

  const show = (query: string) =>
    mount(ProfileActivity, {
      target: document.body,
      props: { username: "alice", query: new URLSearchParams(query), onquery: () => {} }
    });

  it("places a deep page among every kind, never asking for more than a request holds", async () => {
    // finished transfers at even minutes, blocks at odd ones: 1040 lines, newest first
    const at = (minute: number) => new Date(Date.UTC(2026, 0, 1, 0, minute)).toISOString();
    const N = 520;
    const net = fakeNetwork((url) => {
      const offset = Number(url.searchParams.get("offset"));
      const limit = Number(url.searchParams.get("limit"));
      const count = Math.max(0, Math.min(limit, N - offset));
      const newest = Array.from({ length: count }, (_, i) => N - 1 - offset - i);
      if (url.pathname.endsWith("/events")) {
        return {
          items: newest.map((n) => ({
            id: n,
            type: "UserUnblocked",
            timestamp: at(2 * n + 1),
            data: { username: "alice", by: "me", reason: "manual" }
          })),
          total: N
        };
      }
      if (url.pathname.endsWith("/transfers")) {
        if (url.searchParams.get("state") !== "Completed") return { items: [], total: 0 };
        return {
          items: newest.map((n) => ({
            id: `t${n}`,
            direction: "Download",
            filename: `@@a\\${n}.flac`,
            state: "Completed, Succeeded",
            requestedAt: at(0),
            endedAt: at(2 * n)
          })),
          total: N
        };
      }
      return undefined;
    });
    const component = show("page=21&per_page=50");
    await flush();
    const lines = [...document.querySelectorAll("li")].map((li) => li.textContent?.trim() ?? "");
    // lines 1001 to 1040, the oldest: from block 19 down to transfer 0
    expect(lines).toHaveLength(40);
    expect(lines[0]).toContain("Unblocked by me");
    expect(lines.at(-1)).toContain("Downloaded 0.flac");
    expect(document.body.textContent).toContain("1,001–1,040 of 1,040 lines");
    const limits = net.requests.map((r) => Number(r.url.searchParams.get("limit") ?? 0));
    expect(Math.max(...limits)).toBeLessThanOrEqual(500);
    unmount(component);
  });

  it("says a read that failed, but not a conversation never had", async () => {
    const read = async (messages: unknown, rest: unknown) => {
      fakeNetwork((url) =>
        url.pathname.endsWith("/messages")
          ? messages
          : url.pathname.endsWith("/events") || url.pathname.endsWith("/transfers")
            ? rest
            : undefined
      );
      const component = show("");
      await flush();
      const notices = [...document.querySelectorAll("[role=alert]")].map((n) =>
        n.textContent?.replace("Retry", "").trim()
      );
      unmount(component);
      vi.unstubAllGlobals();
      return notices;
    };
    const none = { items: [], total: 0 };
    const busy = { status: 500, body: { error: "Database busy" } };
    expect(await read({ status: 404, body: { error: "Not found" } }, none)).toEqual([]);
    expect(await read(busy, none)).toEqual(["Database busy"]);
  });
});
