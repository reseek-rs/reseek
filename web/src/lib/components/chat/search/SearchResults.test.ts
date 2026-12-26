import { createRawSnippet, flushSync, mount, unmount } from "svelte";
import { afterEach, describe, expect, it, vi } from "vitest";

import { chat } from "#lib/chat/chat.svelte.js";
import { ChatSearch } from "#lib/chat/search/search.svelte.js";
import { flush } from "#lib/testing/flush.js";
import { fakeNetwork } from "#lib/testing/network.js";

import SearchResults from "./SearchResults.svelte";

vi.mock("$app/navigation", () => ({ goto: vi.fn() }));

describe("the chat search's results", () => {
  afterEach(() => {
    chat.clear();
    vi.unstubAllGlobals();
    document.body.innerHTML = "";
  });

  it("shows a long category's first rooms until all are asked for", async () => {
    fakeNetwork((url) => {
      if (url.pathname.endsWith("/rooms/available")) {
        return Array.from({ length: 25 }, (_, n) => ({
          name: `floyd${n}`,
          userCount: 1,
          isPrivate: false,
          isOwned: false,
          isModerated: false,
          joined: false
        }));
      }
      if (url.pathname.endsWith("/rooms/history")) return { rooms: [] };
      if (url.pathname.endsWith("/users")) return { items: [], total: 0 };
      if (url.pathname.endsWith("/messages/search")) return { items: [], total: 0 };
      return undefined;
    });
    const search = new ChatSearch(
      () => "floyd",
      () => "all",
      20
    );
    const component = mount(SearchResults, {
      target: document.body,
      props: {
        search,
        q: "floyd",
        kind: "all",
        lead: createRawSnippet(() => ({ render: () => "<span></span>" })),
        onjoin: () => {},
        onnew: () => {}
      }
    });
    await search.settled();
    await flush();
    const rooms = () => document.querySelectorAll('[data-line^="room:"]').length;
    expect(rooms()).toBe(20);
    const more = [...document.querySelectorAll<HTMLElement>("[role=row]")].find(
      (row) => row.textContent?.trim() === "Show all 25 rooms"
    )!;
    more.click();
    flushSync();
    expect(rooms()).toBe(25);
    unmount(component);
  });
});
