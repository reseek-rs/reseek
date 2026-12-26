import { goto } from "$app/navigation";
import { flushSync, mount, unmount } from "svelte";
import { afterEach, describe, expect, it, vi } from "vitest";

import { chat } from "#lib/chat/chat.svelte.js";
import Username from "#lib/components/users/Username.svelte";
import { session } from "#lib/session.svelte.js";
import { joinedRoom } from "#lib/testing/fixtures.js";
import { flush } from "#lib/testing/flush.js";
import { press } from "#lib/testing/keys.js";
import { installMedia } from "#lib/testing/media.js";
import { fakeNetwork } from "#lib/testing/network.js";

import ChatPage from "./ChatPage.svelte";

vi.mock("$app/navigation", () => ({ goto: vi.fn(), afterNavigate: vi.fn() }));

const hit = (localId: number) => ({
  kind: "private",
  room: null,
  username: "alice",
  timestamp: "2026-10-26T10:00:00Z",
  message: "floyd",
  localId,
  snippet: "<mark>floyd</mark>"
});

describe("the chat page", () => {
  let component: ReturnType<typeof mount> | null = null;
  afterEach(() => {
    if (component) unmount(component);
    component = null;
    chat.clear();
    session.principal = null;
    vi.unstubAllGlobals();
    vi.mocked(goto).mockClear();
    document.body.innerHTML = "";
  });

  it("moves between chats with Alt and the arrows on a narrow screen, the list closed", () => {
    installMedia();
    session.principal = { name: "me", role: "ReadWrite" } as never;
    fakeNetwork(() => undefined);
    chat.rooms.reconcile([
      joinedRoom("indie", { lastMessageAt: "2026-10-26T10:00:00Z" }),
      joinedRoom("jazz", { lastMessageAt: "2026-10-26T11:00:00Z" })
    ]);
    component = mount(ChatPage, {
      target: document.body,
      props: {
        target: { kind: "room", name: "jazz" },
        at: null,
        q: "",
        kind: "all",
        place: { page: 1, size: 50 }
      }
    });
    flushSync();
    expect(document.querySelector('[aria-label="Rooms and conversations"]')).toBeNull();
    // with Shift it is the list's key for moving a pin
    window.dispatchEvent(
      new KeyboardEvent("keydown", { key: "ArrowDown", altKey: true, shiftKey: true })
    );
    expect(goto).not.toHaveBeenCalled();
    window.dispatchEvent(new KeyboardEvent("keydown", { key: "ArrowDown", altKey: true }));
    expect(goto).toHaveBeenCalledWith("#/chat/rooms/indie", { reset: false });
  });

  it("leaves Alt+Down to a username, which shows its card, and stays on the chat", () => {
    installMedia();
    session.principal = { name: "me", role: "ReadWrite" } as never;
    fakeNetwork(() => undefined);
    chat.rooms.reconcile([
      joinedRoom("indie", { lastMessageAt: "2026-10-26T10:00:00Z" }),
      joinedRoom("jazz", { lastMessageAt: "2026-10-26T11:00:00Z" })
    ]);
    component = mount(ChatPage, {
      target: document.body,
      props: {
        target: { kind: "room", name: "jazz" },
        at: null,
        q: "",
        kind: "all",
        place: { page: 1, size: 50 }
      }
    });
    const holder = document.body.appendChild(document.createElement("p"));
    const name = mount(Username, { target: holder, props: { name: "alice", card: true } });
    flushSync();
    const link = holder.querySelector("a")!;
    link.focus();
    press(link, "ArrowDown", { altKey: true });
    expect(goto).not.toHaveBeenCalled();
    expect(document.querySelector('[role="dialog"][aria-label="Profile of alice"]')).not.toBeNull();
    unmount(name);
  });

  it("keeps a chat opened from the results when their page has gone", async () => {
    installMedia();
    session.principal = { name: "me", role: "ReadWrite" } as never;
    fakeNetwork((url) =>
      url.pathname.endsWith("/messages/search") ? { items: [], total: 2 } : undefined
    );
    chat.rooms.reconcile([joinedRoom("jazz")]);
    component = mount(ChatPage, {
      target: document.body,
      props: {
        target: { kind: "room", name: "jazz" },
        at: 60,
        q: "line",
        kind: "all",
        place: { page: 3, size: 50 }
      }
    });
    await flush();
    expect(goto).toHaveBeenCalledWith("#/chat/rooms/jazz?at=60&q=line", {
      replace: true,
      reset: false
    });
  });

  it("shows none of the last search's messages while a new one is read", async () => {
    installMedia();
    session.principal = { name: "me", role: "ReadWrite" } as never;
    fakeNetwork((url) => {
      if (url.pathname.endsWith("/messages/search")) {
        // the new search's messages are still on their way
        if (url.searchParams.get("q")?.includes("line")) return new Promise(() => {});
        return { items: [hit(1), hit(2)], total: 2 };
      }
      if (url.pathname.endsWith("/rooms/available")) return [];
      if (url.pathname.endsWith("/rooms/history")) return { rooms: [] };
      if (url.pathname.endsWith("/users")) return { items: [], total: 0 };
      return undefined;
    });
    const props = $state({
      target: "search" as const,
      at: null,
      q: "floyd",
      kind: "all" as const,
      place: { page: 1, size: 50 }
    });
    component = mount(ChatPage, { target: document.body, props });
    await flush();
    const hits = () => document.querySelectorAll('[data-line^="hit:"]').length;
    expect(hits()).toBe(2);
    props.q = "line";
    await flush();
    expect(document.querySelector("h2")?.textContent).toContain('Results for "line"');
    expect(hits()).toBe(0);
  });

  it("shows none of the last search's messages while a page past the end moves back", async () => {
    installMedia();
    session.principal = { name: "me", role: "ReadWrite" } as never;
    fakeNetwork((url) => {
      if (url.pathname.endsWith("/messages/search")) {
        if (url.searchParams.get("q")?.includes("line")) {
          // the page asked for is past the end, and the last page is still on its way
          if (url.searchParams.get("offset") !== "0") return { items: [], total: 2 };
          return new Promise(() => {});
        }
        return { items: [hit(1), hit(2)], total: 2 };
      }
      if (url.pathname.endsWith("/rooms/available")) return [];
      if (url.pathname.endsWith("/rooms/history")) return { rooms: [] };
      if (url.pathname.endsWith("/users")) return { items: [], total: 0 };
      return undefined;
    });
    const props = $state({
      target: "search" as const,
      at: null,
      q: "floyd",
      kind: "all" as const,
      place: { page: 1, size: 50 }
    });
    component = mount(ChatPage, { target: document.body, props });
    await flush();
    const hits = () => document.querySelectorAll('[data-line^="hit:"]').length;
    expect(hits()).toBe(2);
    props.q = "line";
    props.place = { page: 9, size: 50 };
    await flush();
    expect(hits()).toBe(0);
  });
});
