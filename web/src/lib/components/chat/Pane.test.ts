import { flushSync, mount, unmount } from "svelte";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import type { Schemas } from "#lib/api/client.js";
import { app } from "#lib/app.svelte.js";
import { chat, type JoinedRoom } from "#lib/chat/chat.svelte.js";
import { ECHO_WAIT } from "#lib/chat/pane.svelte.js";
import { chatLayout } from "#lib/chat/prefs.svelte.js";
import { live } from "#lib/live/live.svelte.js";
import { session } from "#lib/session.svelte.js";
import { conversation, joinedRoom } from "#lib/testing/fixtures.js";
import { flush } from "#lib/testing/flush.js";
import { connected } from "#lib/testing/live.js";
import { fakeNetwork } from "#lib/testing/network.js";

import Pane from "./Pane.svelte";

vi.mock("$app/navigation", () => ({ goto: vi.fn(), beforeNavigate: () => {} }));

/** A minute past ten on the test day for each id, so ids past 59 are times too */
const minute = (localId: number) => new Date(Date.UTC(2026, 9, 26, 10, localId)).toISOString();

const privateMessage = (localId: number, fields: Partial<Schemas["PrivateMessage"]> = {}) =>
  ({
    localId,
    id: localId,
    sentAt: minute(localId),
    username: "alice",
    direction: "in",
    message: `hello ${localId}`,
    isAcknowledged: true,
    wasReplayed: false,
    autoReply: false,
    ...fields
  }) as Schemas["PrivateMessage"];

const roomMessage = (localId: number, fields: Partial<Schemas["RoomMessage"]> = {}) =>
  ({
    localId,
    sentAt: minute(localId),
    username: "bob",
    message: `room ${localId}`,
    roomName: "indie",
    self: false,
    isMention: false,
    hidden: false,
    ...fields
  }) as Schemas["RoomMessage"];

/** The joined room indie, `fields` over it, whose stored messages `messages` answers */
const indie = (messages: (url: URL) => unknown, fields: Partial<JoinedRoom> = {}) => {
  chat.rooms.upsert(joinedRoom("indie", { userCount: 2, ...fields }));
  return fakeNetwork((url, method) => {
    if (url.pathname.endsWith("/rooms/joined/indie/messages") && method === "GET") {
      return messages(url);
    }
    if (url.pathname.endsWith("/rooms/joined/indie")) {
      return { name: "indie", isPrivate: false, users: [], tickers: [], messages: null };
    }
    if (method === "POST") return { status: 201 };
    return undefined;
  });
};

describe("a chat pane", () => {
  let component: ReturnType<typeof mount> | null = null;

  beforeEach(() => {
    session.principal = { name: "me", role: "administrator" } as never;
    app.state = { user: { username: "me" }, server: { state: "loggedIn" } } as never;
    Object.defineProperty(document, "visibilityState", { value: "visible", configurable: true });
  });
  afterEach(() => {
    vi.useRealTimers();
    if (component) unmount(component);
    component = null;
    live.stop();
    chat.clear();
    Reflect.deleteProperty(document, "hidden");
    session.principal = null;
    app.state = null;
    vi.unstubAllGlobals();
    vi.restoreAllMocks();
    document.body.innerHTML = "";
  });

  /** Lets pending fetches and zero-delay timers run under fake timers, then updates the page */
  const step = async () => {
    for (let i = 0; i < 4; i++) await vi.advanceTimersByTimeAsync(0);
    flushSync();
  };
  const rows = () => [...document.querySelectorAll<HTMLElement>("[data-message]")];
  const ids = () => rows().map((r) => r.dataset.message);
  const row = (id: number) => document.querySelector<HTMLElement>(`[data-message="${id}"]`)!;

  it("shows the server's notices read-only, with no composer and nothing about a person", async () => {
    const notice = (localId: number) =>
      privateMessage(localId, { username: "server", message: `notice ${localId}` });
    const net = connected(
      (url) =>
        url.pathname.endsWith("/conversations/server/messages")
          ? { messages: [notice(1)], hasMore: false }
          : undefined,
      "administrator"
    );
    component = mount(Pane, {
      target: document.body,
      props: { target: { kind: "user", name: "server" } }
    });
    await flush();
    expect(ids()).toEqual(["1"]);
    expect(document.querySelector("h2")?.textContent).toBe("Server");
    expect(document.querySelector("textarea")).toBeNull();
    expect(document.querySelector("[aria-label='Quote']")).toBeNull();
    expect(row(1).textContent).not.toContain("server");
    expect(row(1).querySelector("a")).toBeNull();
    expect(row(1).querySelector("time")?.className).not.toContain("invisible");

    // a frame is built before the notice is acknowledged, which must not read as unread: the
    // pane at the newest messages would acknowledge an unread one
    const fresh = { ...notice(2), isAcknowledged: false };
    net.frame("conversations.message", { username: "server", message: fresh });
    await flush();
    expect(ids()).toEqual(["1", "2"]);
    expect(net.requests.filter((r) => r.method !== "GET")).toEqual([]);
  });

  it("adds a conversation's new message without rebuilding the rows or losing a selection", async () => {
    const unread = [privateMessage(1), privateMessage(2, { isAcknowledged: false })];
    const net = connected((url, method) => {
      if (url.pathname.endsWith("/conversations/alice/messages") && method === "GET") {
        const after = Number(url.searchParams.get("afterLocalId") ?? 0);
        return { messages: unread.filter((m) => m.localId > after), hasMore: false };
      }
      if (url.pathname.endsWith("/conversations/alice") && method === "GET") return { status: 404 };
      if (method === "POST") return { status: url.pathname.endsWith("/messages") ? 201 : 204 };
      return undefined;
    }, "administrator");
    net.frame("chat.unread", {
      conversations: { alice: 1 },
      rooms: {},
      total: 1,
      totalMentions: 0
    });
    component = mount(Pane, {
      target: document.body,
      props: { target: { kind: "user", name: "alice" } }
    });
    await flush();
    expect(ids()).toEqual(["1", "2"]);
    // the pane at the bottom of a visible tab reads it: the conversation is acknowledged, and
    // the count drops at once
    const acknowledged = net.requests.filter((r) => r.url.pathname.endsWith("/acknowledge"));
    expect(acknowledged.map((r) => r.url.pathname)).toEqual([
      "/api/v0/conversations/alice/acknowledge"
    ]);
    expect(chat.total).toBe(0);
    net.frame("chat.unread", { conversations: {}, rooms: {}, total: 0, totalMentions: 0 });
    await flush();
    expect(chat.total).toBe(0);

    const first = row(1);
    const second = row(2);
    document.getSelection()!.setBaseAndExtent(first, 0, second, second.childNodes.length);
    net.frame("conversations.message", { username: "alice", message: privateMessage(3) });
    await flush();
    expect(ids()).toEqual(["1", "2", "3"]);
    expect(row(1)).toBe(first);
    expect(row(2)).toBe(second);
    const selection = document.getSelection()!;
    expect(selection.isCollapsed).toBe(false);
    expect(selection.anchorNode).toBe(first);
    expect(selection.focusNode).toBe(second);
    selection.removeAllRanges();

    // a message we send shows at once and goes once the daemon has it, which leaves nothing unread
    const box = document.querySelector<HTMLTextAreaElement>('textarea[aria-label="Message"]')!;
    box.value = "hi back";
    box.dispatchEvent(new Event("input", { bubbles: true }));
    box.dispatchEvent(
      new KeyboardEvent("keydown", { key: "Enter", bubbles: true, cancelable: true })
    );
    flushSync();
    expect(document.body.textContent).toContain("Sending");
    await flush();
    const sent = net.requests.find(
      (r) => r.method === "POST" && r.url.pathname.endsWith("/messages")
    );
    expect(sent?.body).toEqual({ message: "hi back" });
    net.frame("conversations.message", {
      username: "alice",
      message: privateMessage(4, { direction: "out", id: null, message: "hi back" })
    });
    await flush();
    expect(ids()).toEqual(["1", "2", "3", "4"]);
    expect(document.body.textContent).not.toContain("Sending");
    expect(chat.total).toBe(0);
  });

  // two pages of a hundred messages, as a short page would say nothing newer is left
  it("acknowledges a conversation opened at an old message only once the newest are shown", async () => {
    vi.useFakeTimers();
    // jsdom measures every line as 0 high, which would draw them all
    vi.spyOn(HTMLElement.prototype, "offsetHeight", "get").mockReturnValue(24);
    const stored = 200;
    const messages = (from: number, to: number) =>
      Array.from({ length: Math.max(0, to - from + 1) }, (_, n) =>
        privateMessage(from + n, { isAcknowledged: false })
      );
    const net = connected((url, method) => {
      if (method === "POST") return { status: 204 };
      if (url.pathname.endsWith("/conversations/alice")) return { status: 404 };
      if (!url.pathname.endsWith("/conversations/alice/messages")) return undefined;
      const limit = Number(url.searchParams.get("limit"));
      const after = url.searchParams.get("afterLocalId");
      if (after !== null) {
        const to = Math.min(stored, Number(after) + limit);
        return { messages: messages(Number(after) + 1, to), hasMore: to < stored };
      }
      const before = Number(url.searchParams.get("beforeLocalId") ?? stored + 1);
      const from = Math.max(1, before - limit);
      return { messages: messages(from, before - 1), hasMore: from > 1 };
    }, "administrator");
    component = mount(Pane, {
      target: document.body,
      props: { target: { kind: "user", name: "alice" }, at: 3 }
    });
    await step();
    expect(net.requests.some((r) => r.url.searchParams.get("afterLocalId") === "3")).toBe(true);
    await step();
    const acknowledged = () => net.requests.filter((r) => r.method === "POST");
    expect(acknowledged()).toEqual([]);

    [...document.querySelectorAll("button")]
      .find((b) => b.textContent?.includes("Jump to latest"))!
      .click();
    await step();
    expect(acknowledged().map((r) => r.url.pathname)).toEqual([
      "/api/v0/conversations/alice/acknowledge"
    ]);
  });

  it("pages a room's history up, with its gaps as rows, and takes new messages in place", async () => {
    const older = { messages: [roomMessage(1)], hasMore: false, gaps: [] };
    const newest = {
      messages: [roomMessage(10), roomMessage(11)],
      hasMore: true,
      gaps: [
        {
          startedAt: "2026-10-26T10:10:30Z",
          endedAt: "2026-10-26T10:10:50Z",
          reason: "disconnected"
        }
      ]
    };
    const net = indie((url) => (url.searchParams.get("beforeLocalId") ? older : newest));
    live.start();
    component = mount(Pane, {
      target: document.body,
      props: { target: { kind: "room", name: "indie" } }
    });
    await flush();
    expect(ids()).toEqual(["10", "11"]);
    expect(document.querySelectorAll("[role=note]")).toHaveLength(1);
    expect(document.body.textContent).toContain("(disconnected from Soulseek)");
    const ten = row(10);

    // scrolled to the top: the page before the oldest message is read
    const log = document.querySelector<HTMLElement>("[role=log]")!;
    log.dispatchEvent(new Event("scroll"));
    await flush();
    const asked = net.requests.find((r) => r.url.searchParams.get("beforeLocalId"));
    expect(asked?.url.searchParams.get("beforeLocalId")).toBe("10");
    expect(ids()).toEqual(["1", "10", "11"]);
    expect(row(10)).toBe(ten);
    expect(document.body.textContent).toContain("The start of the stored history");

    net.frame("rooms.message", { roomName: "indie", message: roomMessage(12) });
    net.frame("rooms.gap", {
      roomName: "indie",
      gap: { startedAt: "2026-10-26T10:13:00Z", endedAt: null, reason: "fellBehind" }
    });
    await flush();
    expect(ids()).toEqual(["1", "10", "11", "12"]);
    expect(row(10)).toBe(ten);
    expect(document.querySelectorAll("[role=note]")).toHaveLength(2);
    expect(document.body.textContent).toContain("(reseek fell behind)");
  });

  it("shows a room the server refused as not joined, its history read, and joins it again", async () => {
    const net = indie(() => ({ messages: [roomMessage(1)], hasMore: false, gaps: [] }), {
      refused: true
    });
    component = mount(Pane, {
      target: document.body,
      props: { target: { kind: "room", name: "indie" } }
    });
    await flush();
    const joinButton = () =>
      [...document.querySelectorAll("button")].find((b) => b.textContent?.trim() === "Join");
    expect(document.querySelector("header")?.textContent).toContain("Not joined");
    expect(ids()).toEqual(["1"]);
    expect(joinButton()).toBeDefined();

    joinButton()!.click();
    await flush();
    const joined = net.requests.find((r) => r.method === "POST");
    expect(joined?.url.pathname).toBe("/api/v0/rooms/joined");
    expect(joined?.body).toEqual({ name: "indie", private: false });
    // the daemon's list then has it joined
    chat.rooms.upsert(joinedRoom("indie"));
    flushSync();
    expect(joinButton()).toBeUndefined();
    expect(document.querySelector("header")?.textContent).not.toContain("Not joined");
  });

  it("adds no gap from a login to the history of another room", async () => {
    const net = fakeNetwork((url) =>
      url.pathname.endsWith("/rooms/history/indie/messages")
        ? { messages: [roomMessage(1)], hasMore: false, gaps: [] }
        : undefined
    );
    live.start();
    component = mount(Pane, {
      target: document.body,
      props: { target: { kind: "room", name: "indie" } }
    });
    await flush();
    expect(ids()).toEqual(["1"]);

    net.frame("rooms.gap", {
      roomName: "jazz",
      gap: { startedAt: "2026-10-26T10:13:00Z", endedAt: null, reason: "disconnected" }
    });
    await flush();
    expect(document.querySelectorAll("[role=note]")).toHaveLength(0);
  });

  it("keeps joins and leaves out of the messages and folds them in the room's activity", async () => {
    const net = indie(() => ({ messages: [roomMessage(1)], hasMore: false, gaps: [] }), {
      lastReadId: 1
    });
    chatLayout.users = true;
    chatLayout.side = "activity";
    live.start();
    component = mount(Pane, {
      target: document.body,
      props: { target: { kind: "room", name: "indie" } }
    });
    await flush();
    const joined = (username: string) =>
      net.frame("rooms.userJoined", {
        roomName: "indie",
        user: { username, status: "online" } as Schemas["RoomUser"]
      });
    joined("carol");
    await flush();
    const grid = () => document.querySelector("[aria-label='Joins, leaves and status changes']")!;
    const lines = () => [...grid().querySelectorAll("[role=row]")].map((r) => r.ariaLabel);
    expect(lines()).toEqual(["carol joined"]);
    const first = grid().querySelector("[role=row]");
    // a second join soon after folds into the same row; a leave starts a new one above it
    joined("dave");
    net.frame("rooms.userLeft", { roomName: "indie", username: "carol" });
    await flush();
    expect(lines()).toEqual(["carol left", "carol and dave joined"]);
    expect(grid().querySelectorAll("[role=row]")[1]).toBe(first);
    const log = document.querySelector("[role=log]")!;
    expect(ids()).toEqual(["1"]);
    expect(log.textContent).not.toMatch(/joined|left/);
  });

  /**
   * Mounts the pane of a room with one message and one ticker on its wall; gives back what it has
   * read, a way to hide the tab and show it again, which the pane reloads on, and a way to select
   * the text of an element or none
   */
  const reloading = async () => {
    chat.rooms.upsert(joinedRoom("indie", { userCount: 2 }));
    const net = fakeNetwork((url) => {
      if (url.pathname.endsWith("/rooms/joined/indie/messages")) {
        return { messages: [roomMessage(1)], hasMore: false, gaps: [] };
      }
      if (url.pathname.endsWith("/rooms/joined/indie")) {
        const tickers = [{ username: "bob", ticker: "listening to dub", hidden: false }];
        return { name: "indie", isPrivate: false, users: [], tickers, messages: null };
      }
      return undefined;
    });
    chatLayout.users = true;
    chatLayout.side = "wall";
    let hidden = false;
    Object.defineProperty(document, "hidden", { configurable: true, get: () => hidden });
    component = mount(Pane, {
      target: document.body,
      props: { target: { kind: "room", name: "indie" } }
    });
    await flush();
    /** what the pane has read: its room, and its room's messages */
    const reads = () => {
      const paths = net.requests.filter((r) => r.method === "GET").map((r) => r.url.pathname);
      return {
        room: paths.filter((p) => p.endsWith("/rooms/joined/indie")).length,
        messages: paths.filter((p) => p.endsWith("/messages")).length
      };
    };
    const comeBack = async () => {
      for (const value of [true, false]) {
        hidden = value;
        document.dispatchEvent(new Event("visibilitychange"));
      }
      await flush();
    };
    const select = async (element: Element | null) => {
      if (element) document.getSelection()!.selectAllChildren(element);
      else document.getSelection()!.removeAllRanges();
      document.dispatchEvent(new Event("selectionchange"));
      await flush();
    };
    return { reads, comeBack, select };
  };

  it("holds a room's members back from a reload while text on its wall is selected", async () => {
    const { reads, comeBack, select } = await reloading();
    const before = reads();
    await select(document.querySelector("[aria-label='Tickers'] p"));
    await comeBack();
    // the messages read again; the members, whose reload reorders the wall, wait
    expect(reads()).toEqual({ room: before.room, messages: before.messages + 1 });
    await select(null);
    expect(reads().room).toBe(before.room + 1);
  });

  it("holds the messages back from a reload while text in one is selected", async () => {
    const { reads, comeBack, select } = await reloading();
    const before = reads();
    await select(document.querySelector("[data-message] p"));
    await comeBack();
    // the members read again; the messages wait
    expect(reads()).toEqual({ room: before.room + 1, messages: before.messages });
    await select(null);
    expect(reads().messages).toBe(before.messages + 1);
  });

  it("shows a room message the server never echoed as not sent, and takes a late echo", async () => {
    vi.useFakeTimers();
    const net = indie(() => ({ messages: [roomMessage(1)], hasMore: false, gaps: [] }));
    live.start();
    component = mount(Pane, {
      target: document.body,
      props: { target: { kind: "room", name: "indie" } }
    });
    await step();
    const box = document.querySelector<HTMLTextAreaElement>('textarea[aria-label="Message"]')!;
    box.value = "anyone here";
    box.dispatchEvent(new Event("input", { bubbles: true }));
    box.dispatchEvent(
      new KeyboardEvent("keydown", { key: "Enter", bubbles: true, cancelable: true })
    );
    await step();
    // the daemon took it and the echo is still to come: the row stays, no longer sending
    expect(net.requests.some((r) => r.method === "POST")).toBe(true);
    expect(ids()).toHaveLength(2);
    expect(document.body.textContent).not.toContain("Sending");
    expect(document.body.textContent).not.toContain("Not sent");
    await vi.advanceTimersByTimeAsync(ECHO_WAIT);
    flushSync();
    expect(document.body.textContent).toContain("Not sent");
    expect(ids()).toHaveLength(2);
    // the echo came after all: it takes the row's place
    net.frame("rooms.message", {
      roomName: "indie",
      message: roomMessage(2, { username: "me", self: true, message: "anyone here" })
    });
    await step();
    expect(ids()).toEqual(["1", "2"]);
    expect(document.body.textContent).not.toContain("Not sent");
  });

  it("quotes a message from its right-click menu into the composer, which keeps the keys", async () => {
    indie(() => ({ messages: [roomMessage(1), roomMessage(2)], hasMore: false, gaps: [] }));
    live.start();
    component = mount(Pane, {
      target: document.body,
      props: { target: { kind: "room", name: "indie" } }
    });
    await flush();
    const composer = document.querySelector<HTMLTextAreaElement>("textarea")!;
    composer.focus();
    const at = { bubbles: true, cancelable: true, clientX: 5, clientY: 5 };
    row(1).dispatchEvent(new MouseEvent("contextmenu", at));
    await flush();
    const quote = [...document.querySelectorAll<HTMLElement>('[role="menuitem"]')].find((i) =>
      i.textContent?.includes("Quote")
    )!;
    quote.click();
    await flush();
    await vi.waitFor(() => expect(document.querySelector('[role="menu"]')).toBeNull());
    await flush();
    expect(document.activeElement).toBe(composer);
    expect(composer.value).toMatch(/^\[/);
  });

  it("offers the names in the chat for @, ourselves left out and each once", async () => {
    const member = (username: string) => ({ username, self: username === "me" }) as never;
    fakeNetwork((url) => {
      if (url.pathname.endsWith("/conversations/alice/messages")) {
        return { messages: [], hasMore: false };
      }
      if (url.pathname.endsWith("/rooms/joined/indie/messages")) {
        return { messages: [], hasMore: false, gaps: [] };
      }
      if (url.pathname.endsWith("/rooms/joined/indie")) {
        const users = [member("me"), member("mel")];
        return { name: "indie", isPrivate: false, users, tickers: [], messages: null };
      }
      return undefined;
    });
    chat.rooms.upsert(joinedRoom("indie"));
    chat.conversations.upsert(conversation("alice"));
    chat.conversations.upsert(conversation("me"));
    const offered = async (target: { kind: "room" | "user"; name: string }) => {
      component = mount(Pane, { target: document.body, props: { target } });
      await flush();
      const box = document.querySelector<HTMLTextAreaElement>('textarea[aria-label="Message"]')!;
      box.value = "@";
      box.setSelectionRange(1, 1);
      box.dispatchEvent(new Event("input", { bubbles: true }));
      flushSync();
      const names = [...document.querySelectorAll('[aria-label="Usernames"] [role="option"]')];
      unmount(component);
      component = null;
      return names.map((o) => o.textContent?.trim());
    };
    expect(await offered({ kind: "room", name: "indie" })).toEqual(["mel"]);
    expect(await offered({ kind: "user", name: "alice" })).toEqual(["alice"]);
  });

  it("keeps a user's card open while the list moves itself for a new message", async () => {
    const net = connected((url, method) => {
      if (url.pathname.endsWith("/conversations/alice/messages")) {
        return { messages: [privateMessage(1)], hasMore: false };
      }
      if (url.pathname.endsWith("/users/alice")) return { username: "alice", known: false };
      if (method === "POST") return { status: 204 };
      return undefined;
    }, "administrator");
    component = mount(Pane, {
      target: document.body,
      props: { target: { kind: "user", name: "alice" } }
    });
    await flush();
    const card = () => document.querySelector('[role="dialog"][aria-label="Profile of alice"]');
    // the name, not the face beside it, which links to the profile
    row(1).querySelector<HTMLAnchorElement>("a:not([aria-hidden])")!.click();
    await flush();
    expect(card()).not.toBeNull();

    net.frame("conversations.message", { username: "alice", message: privateMessage(2) });
    await flush();
    expect(ids()).toEqual(["1", "2"]);
    // a list at its end keeps to it as the new line is measured, a scroll the browser announces
    // and jsdom, which lays nothing out, does not
    document.querySelector('[role="log"]')!.dispatchEvent(new Event("scroll"));
    await flush();
    expect(card()).not.toBeNull();
  });
});
