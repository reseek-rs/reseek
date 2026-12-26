import { flushSync } from "svelte";
import { afterEach, describe, expect, it } from "vitest";

import type { Outcome } from "#lib/request.js";
import { flush } from "#lib/testing/flush.js";

import { type Page, Paged } from "./paged.svelte";
import type { Place } from "./pages";

type Row = { id: string; name: string };
type Read = { q: string; offset: number; answer: (rows: Row[], total: number) => Promise<void> };

describe("a list the daemon pages", () => {
  let stop: (() => void) | null = null;
  afterEach(() => {
    stop?.();
    stop = null;
  });

  /** the list at `place`; with `follow` off the address takes a move only when the test says */
  const start = (place: Place = { page: 1, size: 25 }, follow = true) => {
    const address = $state({ place, q: "" });
    const reads: Read[] = [];
    const moves: Place[] = [];
    let list!: Paged<Row, { q: string }>;
    stop = $effect.root(() => {
      list = new Paged({
        key: (r) => r.id,
        query: () => ({ q: address.q }),
        place: () => address.place,
        onplace: (next) => {
          moves.push(next);
          if (follow) address.place = { ...next };
        },
        read: (query, at) =>
          new Promise<Outcome<Page<Row>>>((resolve) =>
            reads.push({
              q: query.q,
              offset: at.offset,
              answer: async (items, total) => {
                resolve({ ok: true, data: { items, total } });
                await flush();
              }
            })
          )
      });
    });
    flushSync();
    return { list, address, reads, moves };
  };
  const row = (id: string, name = id) => ({ id, name });

  it("takes no answer a later read overtook", async () => {
    const { list, address, reads } = start();
    address.q = "jazz";
    flushSync();
    expect(reads.map((r) => r.q)).toEqual(["", "jazz"]);
    await reads[1].answer([row("b")], 1);
    await reads[0].answer([row("a")], 1);
    expect(list.items.map((r) => r.id)).toEqual(["b"]);
  });

  it("says its rows answer the query before only until the new one's answer comes", async () => {
    const { list, address, reads } = start();
    await reads[0].answer([row("a")], 1);
    expect(list.current).toBe(true);
    address.q = "jazz";
    flushSync();
    expect(list.current).toBe(false);
    address.q = "rock";
    flushSync();
    await reads[1].answer([row("b")], 1);
    expect(list.current).toBe(false);
    await reads[2].answer([row("c")], 1);
    expect(list.current).toBe(true);
    expect(list.items.map((r) => r.id)).toEqual(["c"]);
  });

  it("patches a row read again in place", async () => {
    const { list, reads } = start();
    await reads[0].answer([row("a", "old"), row("b")], 2);
    const held = list.items[0];
    list.reload();
    await reads[1].answer([row("a", "new"), row("b")], 2);
    expect(list.items[0]).toBe(held);
    expect(held.name).toBe("new");
  });

  it("moves to the last page when the one shown is past the end", async () => {
    const { list, reads, moves } = start({ page: 3, size: 25 });
    await reads[0].answer([], 30);
    expect(moves).toEqual([{ page: 2, size: 25 }]);
    expect(reads.at(-1)!.offset).toBe(25);
    await reads.at(-1)!.answer([row("z")], 30);
    expect(list.items.map((r) => r.id)).toEqual(["z"]);
  });

  it("reads a page moved to at once, and not again as the address gives it back", async () => {
    const { list, address, reads } = start(undefined, false);
    await reads[0].answer([row("a")], 60);
    list.go({ page: 2, size: 25 });
    flushSync();
    expect(reads.map((r) => r.offset)).toEqual([0, 25]);
    address.place = { page: 2, size: 25 };
    flushSync();
    expect(reads.map((r) => r.offset)).toEqual([0, 25]);
    expect(list.page).toBe(2);
  });
});
