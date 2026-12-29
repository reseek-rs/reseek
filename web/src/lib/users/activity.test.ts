import { afterEach, describe, expect, it, vi } from "vitest";

import { fakeNetwork } from "#lib/testing/network.js";

import { activityReader } from "./activity.js";

describe("reading a user's activity", () => {
  afterEach(() => vi.unstubAllGlobals());

  it("says each kind of line in words", async () => {
    const at = "2026-01-01T00:00:00Z";
    const transfer = { kind: "transfer", at, direction: "Download", filename: "@@a\\b\\one.flac" };
    fakeNetwork(() => ({
      items: [
        { ...transfer, id: "1", state: "Completed, Succeeded", exception: null },
        { ...transfer, id: "2", state: "Completed, TimedOut", exception: "No answer" },
        { ...transfer, id: "3", direction: "Upload", state: "Queued, Locally", exception: null },
        { kind: "messages", at, day: "2026-01-01", count: 3 },
        { kind: "blocked", at, id: "4", by: "local:admin", reason: "leech" },
        { kind: "unblocked", at, id: "5", by: "local:admin", reason: "manual" },
        { kind: "unblocked", at, id: "6", by: null, reason: "expired" }
      ],
      total: 7,
      next: null
    }));
    const read = await activityReader()("alice", { offset: 0, limit: 50 });
    expect(read.ok && read.data.items.map((entry) => entry.text)).toEqual([
      "Downloaded one.flac",
      "Download of one.flac timed out: No answer",
      "Upload of one.flac requested",
      "3 messages",
      "Blocked by local:admin: leech",
      "Unblocked by local:admin",
      "Block expired"
    ]);
    expect(read.ok && new Set(read.data.items.map((entry) => entry.key)).size).toBe(7);
  });

  it("reads on from the page before, and counts a jump from the nearest page read", async () => {
    const line = (n: number) => ({ kind: "messages", at: "", day: `d${n}`, count: 1 });
    let reads = 0;
    const net = fakeNetwork(() => ({ items: [line(reads)], total: 200, next: `c${++reads}` }));
    const asked = () => {
      const { searchParams } = net.requests.at(-1)!.url;
      return [searchParams.get("before"), searchParams.get("offset")];
    };
    const read = activityReader();
    const page = (n: number) => read("alice", { offset: (n - 1) * 50, limit: 50 });

    await page(1);
    expect(asked()).toEqual([null, "0"]);
    // each page here holds one line, so the cursor it leaves reads on from the line after it
    await page(2);
    expect(asked()).toEqual(["c1", "49"]);
    await page(4);
    expect(asked()).toEqual(["c2", "99"]);
    // a page read again leaves the cursors past it, which were made from the lines of before
    await page(1);
    await page(4);
    expect(asked()).toEqual(["c4", "149"]);
    await read("bob", { offset: 50, limit: 50 });
    expect(asked()).toEqual([null, "50"]);
  });
});
