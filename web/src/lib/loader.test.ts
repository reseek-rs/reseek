import { describe, expect, it } from "vitest";

import { flush } from "#lib/testing/flush.js";

import { Loader } from "./loader.svelte";
import type { Outcome } from "./request";

/** A fetch whose answers the test hands out one at a time */
const slowFetch = () => {
  const pending: ((outcome: Outcome<number>) => void)[] = [];
  const fetch = () => new Promise<Outcome<number>>((resolve) => pending.push(resolve));
  const answer = (outcome: Outcome<number>) => pending.shift()!(outcome);
  return { fetch, pending, answer };
};

describe("Loader", () => {
  it("takes each answer while loads keep being asked for faster than they come back", async () => {
    const { fetch, pending, answer } = slowFetch();
    const kept: number[] = [];
    const loader = new Loader(fetch, (data) => kept.push(data));

    const done = loader.load();
    void loader.load();
    void loader.load();
    expect(pending).toHaveLength(1);

    answer({ ok: true, data: 1 });
    await flush();
    expect(loader.data).toBe(1);
    expect(loader.loading).toBe(false);
    // the loads asked for while the first ran come to one more
    expect(pending).toHaveLength(1);

    void loader.load();
    answer({ ok: true, data: 2 });
    await flush();
    expect(loader.data).toBe(2);

    answer({ ok: true, data: 3 });
    await done;
    expect(loader.data).toBe(3);
    expect(kept).toEqual([1, 2, 3]);
    expect(pending).toHaveLength(0);
  });

  it("starts a keyed loader from the last answer under its key, until the session ends", async () => {
    const first = slowFetch();
    const before = Loader.keyed("numbers", first.fetch);
    void before.load();
    first.answer({ ok: true, data: 7 });
    await flush();

    const kept: number[] = [];
    const again = Loader.keyed("numbers", slowFetch().fetch, (data) => kept.push(data));
    expect([again.data, again.loading, kept]).toEqual([7, false, [7]]);

    Loader.forget();
    const after = Loader.keyed("numbers", slowFetch().fetch);
    expect([after.data, after.loading]).toEqual([undefined, true]);
  });
});
