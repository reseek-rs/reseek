import { mount, unmount } from "svelte";
import { afterEach, describe, expect, it, vi } from "vitest";

import { app } from "#lib/app.svelte.js";
import { ListWindow } from "#lib/lists/virtual.svelte.js";
import { live } from "#lib/live/live.svelte.js";
import { flush } from "#lib/testing/flush.js";
import { connected } from "#lib/testing/live.js";

import PublicFeed from "./PublicFeed.svelte";

/** Types `text` in the feed's filter and presses Enter, which applies it at once */
const filterBy = (text: string) => {
  const box = document.querySelector<HTMLInputElement>('input[aria-label="Filter messages"]')!;
  box.value = text;
  box.dispatchEvent(new Event("input", { bubbles: true }));
  box.dispatchEvent(new KeyboardEvent("keydown", { key: "Enter", bubbles: true }));
};

describe("the public room feed", () => {
  afterEach(() => {
    live.stop();
    app.state = null;
    vi.restoreAllMocks();
    document.body.innerHTML = "";
  });

  it("follows the feed only while it is open, and filters what came", async () => {
    app.state = { server: { isConnected: true } } as never;
    const net = connected(() => undefined, "Administrator");
    const feed = mount(PublicFeed, { target: document.body, props: {} });
    await flush();
    expect(live.topics).toContain("public_rooms");
    expect(document.body.textContent).toContain("Waiting for messages");

    const said = (roomName: string, username: string, message: string) =>
      net.frame("rooms.public_message", {
        roomName,
        username,
        message,
        receivedAt: "2026-11-05T10:00:00Z"
      });
    said("indie", "alice", "anyone have the new rip?");
    said("jazz", "bob", "coltrane all night");
    await flush();
    const lines = () =>
      [...document.querySelectorAll('[role="log"] [data-index]')].map((l) => l.textContent);
    expect(lines()).toHaveLength(2);
    expect(lines()[0]).toContain("#indie");

    filterBy("JAZZ");
    await flush();
    expect(lines()).toHaveLength(1);
    expect(lines()[0]).toContain("coltrane");

    unmount(feed);
    expect(live.topics).not.toContain("public_rooms");
  });

  it("stays where it is while a name's card in it is open, and follows the newest after", async () => {
    app.state = { server: { isConnected: true }, user: { username: "me" } } as never;
    const net = connected(() => undefined, "Administrator");
    const feed = mount(PublicFeed, { target: document.body, props: {} });
    await flush();
    let said = 0;
    const say = async () => {
      said += 1;
      net.frame("rooms.public_message", {
        roomName: "indie",
        username: "alice",
        message: `message ${said}`,
        receivedAt: "2026-11-05T10:00:00Z"
      });
      await flush();
    };
    await say();
    const log = document.querySelector<HTMLElement>('[role="log"]')!;
    // the feed is taken to its newest message through its window
    const followed = vi.spyOn(ListWindow.prototype, "scrollToEnd").mockImplementation(() => {});
    log
      .querySelector("a[href]:not([href*='rooms'])")!
      .dispatchEvent(new KeyboardEvent("keydown", { key: " ", bubbles: true, cancelable: true }));
    await flush();
    expect(document.querySelector('[role="dialog"][aria-label="Profile of alice"]')).not.toBeNull();
    await say();
    expect(followed).not.toHaveBeenCalled();
    document
      .querySelector('[role="dialog"]')!
      .dispatchEvent(
        new KeyboardEvent("keydown", { key: "Escape", bubbles: true, cancelable: true })
      );
    await flush();
    await say();
    expect(followed).toHaveBeenCalled();
    unmount(feed);
  });

  it("counts the messages that come while scrolled up, and no change of the filter", async () => {
    app.state = { server: { isConnected: true } } as never;
    const net = connected(() => undefined, "Administrator");
    const feed = mount(PublicFeed, { target: document.body, props: {} });
    await flush();
    const say = async (message: string) => {
      net.frame("rooms.public_message", {
        roomName: "indie",
        username: "alice",
        message,
        receivedAt: "2026-11-05T10:00:00Z"
      });
      await flush();
    };
    await say("one");
    await say("two");
    // jsdom lays nothing out: the log is taller than its view, which is at its top
    const log = document.querySelector<HTMLElement>('[role="log"]')!;
    Object.defineProperty(log, "scrollHeight", { value: 1000 });
    log.dispatchEvent(new Event("scroll"));
    await flush();
    const button = () => document.querySelector("section > div > button")?.textContent?.trim();
    expect(button()).toBe("Jump to latest");
    await say("three");
    expect(button()).toBe("1 new");

    for (const text of ["two", ""]) {
      filterBy(text);
      await flush();
      expect(button()).toBe("1 new");
    }
    unmount(feed);
  });
});
