import { afterEach, describe, expect, it, vi } from "vitest";

import { live } from "#lib/live/live.svelte.js";
import { userSummary } from "#lib/testing/fixtures.js";
import { connected } from "#lib/testing/live.js";

import { users } from "./users.svelte";

describe("user summaries", () => {
  afterEach(() => {
    live.stop();
    users.clear();
    vi.unstubAllGlobals();
  });

  /** A daemon whose summary reads each wait until the test answers them, in any order */
  const held = () => {
    const reads: ((blocked: boolean) => void)[] = [];
    const net = connected((url) =>
      url.pathname.endsWith("/summary")
        ? new Promise((answer) =>
            reads.push((blocked) =>
              answer(userSummary("alice", blocked ? { block: { username: "alice" } as never } : {}))
            )
          )
        : undefined
    );
    return { net, reads };
  };
  const blocked = () => !!users.get("alice")?.block;

  it("says a user is arriving only until their first summary is here", async () => {
    const { reads } = held();
    expect(users.arriving("alice")).toBe(false);
    const first = users.load("alice");
    await vi.waitFor(() => expect(reads).toHaveLength(1));
    expect(users.arriving("alice")).toBe(true);
    reads[0](false);
    await first;
    expect(users.arriving("alice")).toBe(false);
    // a later read has a summary to show meanwhile
    const again = users.load("alice", { fresh: true });
    await vi.waitFor(() => expect(reads).toHaveLength(2));
    expect(users.arriving("alice")).toBe(false);
    reads[1](false);
    await again;
  });

  it("read fresh after a block show it, though a read from before answers last", async () => {
    const { reads } = held();
    const before = users.load("alice");
    await vi.waitFor(() => expect(reads).toHaveLength(1));
    // the block is made, then read fresh: that read does not join the one on its way
    const fresh = users.load("alice", { fresh: true });
    await vi.waitFor(() => expect(reads).toHaveLength(2));
    reads[1](true);
    await fresh;
    expect(blocked()).toBe(true);
    reads[0](false);
    await before;
    expect(blocked()).toBe(true);
  });

  it("keep what a frame told over a read on its way before it", async () => {
    const { net, reads } = held();
    const loading = users.load("alice");
    await vi.waitFor(() => expect(reads).toHaveLength(1));
    net.frame("users.updated", userSummary("alice", { block: { username: "alice" } as never }));
    await vi.waitFor(() => expect(blocked()).toBe(true));
    reads[0](false);
    await loading;
    expect(blocked()).toBe(true);
  });

  it("keep a buddy a frame told of over a buddy list read before it", async () => {
    let answer!: (body: unknown) => void;
    const net = connected((url) =>
      url.pathname.endsWith("/api/v0/users") ? new Promise((done) => (answer = done)) : undefined
    );
    const loading = users.loadBuddies();
    await vi.waitFor(() => expect(answer).toBeDefined());
    net.frame("users.updated", userSummary("carol", { buddy: { notifyPresence: false } }));
    await vi.waitFor(() => expect(users.buddies.has("carol")).toBe(true));
    answer({ items: [], total: 0 });
    await loading;
    expect(users.buddies.has("carol")).toBe(true);
  });

  it("show a write at once and put it back when it fails, unless a frame came since", async () => {
    const net = connected(() => undefined);
    net.frame("users.updated", userSummary("alice", {}));
    await vi.waitFor(() => expect(users.get("alice")).toBeDefined());
    const failed = users.expect("alice", { buddy: { notifyPresence: false } });
    expect(users.get("alice")?.buddy).toEqual({ notifyPresence: false });
    expect(users.buddies.has("alice")).toBe(true);
    failed();
    expect(users.get("alice")?.buddy).toBeNull();
    expect(users.buddies.has("alice")).toBe(false);

    const late = users.expect("alice", { buddy: { notifyPresence: false } });
    net.frame("users.updated", userSummary("alice", { buddy: { notifyPresence: true } }));
    await vi.waitFor(() => expect(users.get("alice")?.buddy?.notifyPresence).toBe(true));
    late();
    expect(users.get("alice")?.buddy).toEqual({ notifyPresence: true });
  });
});
