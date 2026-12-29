import { goto } from "$app/navigation";
import { createRawSnippet, flushSync, mount, unmount } from "svelte";
import { afterEach, describe, expect, it, vi } from "vitest";

import { chat } from "#lib/chat/chat.svelte.js";
import type { MessageHit, SearchKind } from "#lib/chat/search/match.js";
import { ChatSearch, readHits } from "#lib/chat/search/search.svelte.js";
import { Paged } from "#lib/lists/paged.svelte.js";
import { flush } from "#lib/testing/flush.js";
import { fakeNetwork } from "#lib/testing/network.js";

import SearchResults from "./SearchResults.svelte";

vi.mock("$app/navigation", () => ({ goto: vi.fn() }));

const hit = (localId: number, username: string): MessageHit => ({
  kind: "private",
  roomName: null,
  username,
  sentAt: "2026-10-26T10:00:00Z",
  message: "floyd",
  localId,
  snippet: "<mark>floyd</mark>"
});

/** 25 rooms named for "floyd" on the server's list, and two messages from different users */
const answers = (url: URL) => {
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
  if (url.pathname.endsWith("/api/v0/messages")) {
    return { items: [hit(1, "alice"), hit(2, "bob")], total: 2 };
  }
  return undefined;
};

describe("the chat search's results", () => {
  let stop: (() => void) | null = null;
  afterEach(() => {
    stop?.();
    stop = null;
    chat.clear();
    vi.unstubAllGlobals();
    vi.mocked(goto).mockClear();
    document.body.innerHTML = "";
  });

  /** the search for "floyd" as the chat screen keeps it, the messages 25 to a page */
  const start = async () => {
    fakeNetwork(answers);
    const search = new ChatSearch(() => "floyd");
    let hits!: Paged<MessageHit, { q: string; kind: SearchKind }>;
    stop = $effect.root(() => {
      hits = new Paged({
        key: (h: MessageHit) => `${h.kind}:${h.localId}`,
        query: () => ({ q: "floyd", kind: "all" as SearchKind }),
        place: () => ({ page: 1, size: 25 }),
        onplace: () => {},
        read: (query, at) => readHits(query.q, query.kind, at.offset, at.limit)
      });
    });
    await search.settled();
    await flush();
    return { search, hits };
  };
  const show = (search: ChatSearch, hits: Paged<MessageHit, { q: string; kind: SearchKind }>) =>
    mount(SearchResults, {
      target: document.body,
      props: {
        search,
        hits,
        q: "floyd",
        kind: "all",
        lead: createRawSnippet(() => ({ render: () => "<span></span>" })),
        onjoin: () => {},
        onnew: () => {}
      }
    });

  it("lists every room found, in a part that folds", async () => {
    const { search, hits } = await start();
    const component = show(search, hits);
    flushSync();
    const rooms = () => document.querySelectorAll('[data-line^="room:"]').length;
    expect(rooms()).toBe(25);
    const fold = [...document.querySelectorAll<HTMLButtonElement>("button[aria-expanded]")].find(
      (b) => b.textContent?.includes("Rooms")
    )!;
    fold.click();
    flushSync();
    expect(rooms()).toBe(0);
    expect(document.querySelectorAll('[data-line^="hit:"]').length).toBe(2);
    unmount(component);
  });

  it("leaves focus on the Rooms fold when it is folded", async () => {
    const { search, hits } = await start();
    const component = show(search, hits);
    flushSync();
    const fold = [...document.querySelectorAll<HTMLButtonElement>("button[aria-expanded]")].find(
      (b) => b.textContent?.includes("Rooms")
    )!;
    fold.focus();
    fold.click();
    flushSync();
    expect(document.activeElement).toBe(fold);
    unmount(component);
  });

  it("keeps the page size when the messages searched change", async () => {
    const { search, hits } = await start();
    const component = show(search, hits);
    flushSync();
    const which = document.querySelector<HTMLElement>('[aria-label="Which messages"]')!;
    which.focus();
    which.dispatchEvent(new KeyboardEvent("keydown", { key: "Enter", bubbles: true }));
    flushSync();
    const rooms = [...document.querySelectorAll<HTMLElement>('[role="option"]')].find((o) =>
      o.textContent?.includes("Room messages")
    )!;
    // bits-ui picks an option on pointerup
    rooms.dispatchEvent(new PointerEvent("pointerup", { bubbles: true }));
    flushSync();
    expect(goto).toHaveBeenCalledWith("#/chat/search?q=floyd&in=rooms&per_page=25", {
      replace: true
    });
    unmount(component);
  });

  it("comes back from a chat to the line it was opened from", async () => {
    const { search, hits } = await start();
    let component = show(search, hits);
    flushSync();
    document.querySelector<HTMLElement>('[data-line$=":2"]')!.click();
    flushSync();
    expect(goto).toHaveBeenCalledWith("#/chat/bob?at=2&q=floyd&per_page=25");
    unmount(component);

    component = show(search, hits);
    flushSync();
    const messages = document.querySelector<HTMLElement>('[role="grid"][aria-label="Messages"]')!;
    expect(document.activeElement).toBe(messages);
    const active = document.getElementById(messages.getAttribute("aria-activedescendant")!);
    expect(active?.getAttribute("data-line")).toMatch(/:2$/);
    unmount(component);
  });
});
