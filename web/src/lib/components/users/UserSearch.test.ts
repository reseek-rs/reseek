import { goto } from "$app/navigation";
import { flushSync, mount, unmount } from "svelte";
import { afterEach, describe, expect, it, vi } from "vitest";

import { app } from "#lib/app.svelte.js";
import { userSummary } from "#lib/testing/fixtures.js";
import { flush, flushFaked } from "#lib/testing/flush.js";
import { pressEnter } from "#lib/testing/keys.js";
import { fakeNetwork } from "#lib/testing/network.js";
import { TYPING_PAUSE } from "#lib/ui/keys.js";

import UserSearch from "./UserSearch.svelte";

vi.mock("$app/navigation", () => ({ goto: vi.fn() }));

describe("the user search box", () => {
  afterEach(() => {
    app.state = null;
    vi.mocked(goto).mockClear();
    vi.useRealTimers();
    vi.unstubAllGlobals();
    document.body.innerHTML = "";
  });

  it("asks again for a text whose answer came after the text moved on", async () => {
    let release!: () => void;
    const held = new Promise<void>((done) => (release = done));
    const net = fakeNetwork(async (url) => {
      if (!url.pathname.endsWith("/api/v0/users")) return undefined;
      if (url.searchParams.get("q") === "al") await held;
      return { users: [], total: 0 };
    });
    const component = mount(UserSearch, { target: document.body, props: { onsearch: () => {} } });
    const box = document.querySelector<HTMLInputElement>("input")!;
    const type = (text: string) => {
      box.value = text;
      box.dispatchEvent(new Event("input", { bubbles: true }));
      flushSync();
    };
    const asked = (q: string) =>
      net.requests.filter((r) => r.url.searchParams.get("q") === q).length;

    type("al");
    await vi.waitFor(() => expect(asked("al")).toBe(1));
    type("ali");
    release();
    await flush();
    type("al");
    await vi.waitFor(() => expect(asked("al")).toBe(2));
    unmount(component);
  });

  it("opens a user looked up before typing stops, and reads the text no more", async () => {
    vi.useFakeTimers();
    fakeNetwork((url) => {
      if (url.pathname.endsWith("/api/v0/users")) return { users: [], total: 0 };
      return url.pathname.endsWith("/Quick/profile") ? userSummary("Quick") : undefined;
    });
    app.state = { server: { isConnected: true }, user: { username: "me" } } as never;
    const onsearch = vi.fn();
    const component = mount(UserSearch, { target: document.body, props: { onsearch } });
    flushSync();
    const box = document.querySelector<HTMLInputElement>("input")!;
    box.value = "Quick";
    box.dispatchEvent(new Event("input", { bubbles: true }));
    flushSync();

    pressEnter(box);
    await flushFaked();
    await flushFaked();
    expect(goto).toHaveBeenCalledWith(expect.stringMatching(/\/users\/Quick$/));
    // reading the text then would put it in the address, a navigation that ends the profile's
    await vi.advanceTimersByTimeAsync(TYPING_PAUSE * 2);
    expect(onsearch).not.toHaveBeenCalled();
    unmount(component);
  });
});
