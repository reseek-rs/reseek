import { afterEach, describe, expect, it, vi } from "vitest";

import { api } from "#lib/api/client.js";
import type { ConfigView } from "#lib/config/fields.js";
import { toasts } from "#lib/feedback/toast.svelte.js";
import { Loader } from "#lib/loader.svelte.js";
import { call } from "#lib/request.js";
import { fakeNetwork } from "#lib/testing/network.js";
import { fakeOptions } from "#lib/testing/options.js";

import { OwnInterests } from "./interests.svelte";

const LIKED = "soulseek.interests.liked";
const HATED = "soulseek.interests.hated";

/** Our interests, on a view of the options that has been read */
const read = async () => {
  const views = new Loader<ConfigView>(() => call(() => api.GET("/api/v0/options/view")));
  await views.load();
  return new OwnInterests(views);
};

/** What each save set */
const saves = (net: ReturnType<typeof fakeNetwork>) =>
  net.requests
    .filter((r) => r.method === "PATCH")
    .map((r) => (r.body as { set: Record<string, unknown> }).set);

describe("our own interests", () => {
  afterEach(() => {
    toasts.splice(0);
    vi.unstubAllGlobals();
  });

  it("show what the daemon holds once the saves are done, whichever of them failed", async () => {
    const options = fakeOptions();
    let patches = 0;
    fakeNetwork((url, method, body) =>
      method === "PATCH" && ++patches === 1
        ? { status: 500, body: { error: "busy" } }
        : options.answer(url, method, body)
    );
    const interests = await read();
    interests.add("liked", "jazz");
    interests.add("liked", "folk");
    expect(interests.lists.liked, "shown before they are saved").toEqual(["jazz", "folk"]);
    await interests.settled;
    expect(toasts.map((t) => t.text)).toEqual(["busy"]);
    expect(interests.lists.liked).toEqual(["folk"]);
    expect(options.value(LIKED)).toEqual(["folk"]);
  });

  it("skip one already listed and move one from the other list, whatever its case", async () => {
    const options = fakeOptions({ [LIKED]: ["jazz"] });
    const net = fakeNetwork(options.answer);
    const interests = await read();
    interests.add("liked", " Jazz ");
    await interests.settled;
    expect(saves(net)).toEqual([]);

    interests.add("hated", "JAZZ");
    await interests.settled;
    expect(saves(net)).toEqual([{ [LIKED]: [], [HATED]: ["jazz"] }]);
    // the list it leaves is written first, as the two may be in files of their own
    expect(Object.keys(saves(net)[0])).toEqual([LIKED, HATED]);
  });

  it("keep what is changed elsewhere, and refuse a change made from lists it changed", async () => {
    const options = fakeOptions();
    let elsewhere: (() => void) | null = () =>
      options.change({ [LIKED]: ["dub", ...(options.value(LIKED) as string[])] });
    fakeNetwork((url, method, body) => {
      const answer = options.answer(url, method, body);
      // another admin's change lands between the first save and the read after it
      if (method === "PATCH" && elsewhere) {
        elsewhere();
        elsewhere = null;
      }
      return answer;
    });
    const interests = await read();
    interests.add("liked", "jazz");
    interests.add("liked", "folk");
    await interests.settled;
    expect(options.value(LIKED)).toEqual(["dub", "jazz", "folk"]);

    options.change({ [LIKED]: ["dub"] });
    interests.add("hated", "polka");
    await interests.settled;
    expect(toasts.map((t) => t.text)).toEqual([
      "Interests changed meanwhile. Check your changes and save again."
    ]);
    expect(options.value(HATED)).toEqual([]);
    expect(interests.lists, "the daemon's lists show").toEqual({ liked: ["dub"], hated: [] });
  });
});
