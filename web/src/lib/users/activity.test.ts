import { afterEach, describe, expect, it, vi } from "vitest";

import { fakeNetwork } from "#lib/testing/network.js";

import { activityReader } from "./activity.js";

describe("reading a user's activity", () => {
  afterEach(() => vi.unstubAllGlobals());

  it("reads the conversation once across pages, and again after it failed", async () => {
    let answer: unknown = [];
    const net = fakeNetwork((url) =>
      url.pathname.endsWith("/messages") ? answer : { items: [], total: 0 }
    );
    const conversationReads = () =>
      net.requests.filter((r) => r.url.pathname.endsWith("/messages")).length;
    const read = activityReader();

    answer = { status: 500, body: { error: "Database busy" } };
    expect((await read("alice", { offset: 0, limit: 50 })).ok).toBe(false);
    answer = [];
    expect((await read("alice", { offset: 0, limit: 50 })).ok).toBe(true);
    await read("alice", { offset: 50, limit: 50 });
    expect(conversationReads()).toBe(2);
    await read("bob", { offset: 0, limit: 50 });
    expect(conversationReads()).toBe(3);
  });
});
