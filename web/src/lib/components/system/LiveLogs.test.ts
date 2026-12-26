import { flushSync, mount, unmount } from "svelte";
import { afterEach, describe, expect, it, vi } from "vitest";

import { live } from "#lib/live/live.svelte.js";
import { flush } from "#lib/testing/flush.js";
import { fakeNetwork } from "#lib/testing/network.js";
import { box } from "#lib/testing/state.svelte.js";

import LiveLogs from "./LiveLogs.svelte";

const record = (message: string, second: number) =>
  ({
    timestamp: `2026-10-26T10:00:${String(second).padStart(2, "0")}Z`,
    context: "reseek::shares",
    subContext: null,
    level: "Information",
    message
  }) as const;

/** The props of the log at the address `query`, which takes no move */
const at = (query = "") => ({ query: new URLSearchParams(query), onquery: () => {} });

describe("the live log", () => {
  let component: ReturnType<typeof mount> | null = null;
  afterEach(() => {
    if (component) unmount(component);
    component = null;
    live.stop();
    vi.unstubAllGlobals();
    document.body.innerHTML = "";
  });

  const messages = () =>
    [...document.querySelectorAll("[data-line]")].map((l) =>
      l.textContent?.trim().split(/\s+/).pop()
    );

  it("puts new records on top without remaking the rows, and holds them while paused", async () => {
    let buffer = [record("one", 1), record("two", 2)];
    const net = fakeNetwork(() => buffer);
    live.start();
    component = mount(LiveLogs, { target: document.body, props: at() });
    await flush();
    expect(messages()).toEqual(["two", "one"]);
    const two = document.querySelector("[data-line]");

    net.frame("logs.record", record("three", 3));
    await flush();
    expect(messages()).toEqual(["three", "two", "one"]);
    expect(document.querySelectorAll("[data-line]")[1]).toBe(two);

    // the buffer read again keeps the rows already shown
    buffer = [record("one", 1), record("two", 2), record("three", 3)];
    net.frame("logs.buffer", buffer as never);
    await flush();
    expect(document.querySelectorAll("[data-line]")[1]).toBe(two);

    [...document.querySelectorAll("button")].find((b) => b.textContent?.includes("Pause"))!.click();
    flushSync();
    net.frame("logs.record", record("four", 4));
    await flush();
    expect(messages()).toEqual(["three", "two", "one"]);
    const resume = [...document.querySelectorAll("button")].find((b) =>
      b.textContent?.includes("Resume")
    )!;
    expect(resume.textContent).toContain("1 new");
    resume.click();
    flushSync();
    expect(messages()).toEqual(["four", "three", "two", "one"]);
  });

  it("keeps the lines older than the daemon's buffer through a reload, and leaves cleared ones out", async () => {
    // the daemon keeps the newest two records
    let buffer = [record("one", 1), record("two", 2)];
    const net = fakeNetwork(() => buffer);
    live.start();
    component = mount(LiveLogs, { target: document.body, props: at() });
    await flush();
    net.frame("logs.record", record("three", 3));
    net.frame("logs.record", record("four", 4));
    await flush();
    const rows = [...document.querySelectorAll("[data-line]")];

    // "five" was missed while the stream was away
    buffer = [record("four", 4), record("five", 5)];
    document.dispatchEvent(new Event("visibilitychange"));
    await flush();
    expect(messages()).toEqual(["five", "four", "three", "two", "one"]);
    expect([...document.querySelectorAll("[data-line]")].slice(1)).toEqual(rows);

    [...document.querySelectorAll("button")].find((b) => b.textContent?.includes("Clear"))!.click();
    flushSync();
    document.dispatchEvent(new Event("visibilitychange"));
    await flush();
    expect(messages()).toEqual([]);

    // a reopened stream's snapshot is the list
    net.frame("logs.buffer", buffer as never);
    await flush();
    expect(messages()).toEqual(["five", "four"]);
  });

  it("keeps a paused list still when the stream reopens, the snapshot's new records waiting", async () => {
    const net = fakeNetwork(() => [record("one", 1), record("two", 2)]);
    live.start();
    component = mount(LiveLogs, { target: document.body, props: at() });
    await flush();
    const rows = [...document.querySelectorAll("[data-line]")];
    [...document.querySelectorAll("button")].find((b) => b.textContent?.includes("Pause"))!.click();
    flushSync();
    net.frame("logs.buffer", [record("one", 1), record("two", 2), record("three", 3)] as never);
    await flush();
    expect(messages()).toEqual(["two", "one"]);
    expect([...document.querySelectorAll("[data-line]")]).toEqual(rows);
    const resume = [...document.querySelectorAll("button")].find((b) =>
      b.textContent?.includes("Resume")
    )!;
    expect(resume.textContent).toContain("1 new");
    resume.click();
    flushSync();
    expect(messages()).toEqual(["three", "two", "one"]);
  });

  it("keeps a waiting record the reopened stream's snapshot no longer carries", async () => {
    const net = fakeNetwork(() => [record("one", 1), record("two", 2)]);
    live.start();
    component = mount(LiveLogs, { target: document.body, props: at() });
    await flush();
    [...document.querySelectorAll("button")].find((b) => b.textContent?.includes("Pause"))!.click();
    flushSync();
    net.frame("logs.record", record("three", 3));
    await flush();
    // the daemon's buffer has moved past "three" by the time the stream reopens
    net.frame("logs.buffer", [record("four", 4), record("five", 5)] as never);
    await flush();
    expect(messages()).toEqual(["two", "one"]);
    const resume = [...document.querySelectorAll("button")].find((b) =>
      b.textContent?.includes("Resume")
    )!;
    expect(resume.textContent).toContain("3 new");
    resume.click();
    flushSync();
    expect(messages()).toEqual(["five", "four", "three", "two", "one"]);
  });

  it("shows once a record that a read brought and a resumed stream replays", async () => {
    const net = fakeNetwork(() => [record("one", 1), record("two", 2)]);
    live.start();
    component = mount(LiveLogs, { target: document.body, props: at() });
    await flush();
    expect(messages()).toEqual(["two", "one"]);
    net.frame("logs.record", record("two", 2));
    net.frame("logs.record", record("three", 3));
    await flush();
    expect(messages()).toEqual(["three", "two", "one"]);
  });

  it("reads its filters from the address and writes them beside the tab", async () => {
    const net = fakeNetwork(() => [
      { ...record("one", 1), level: "Debug" },
      record("two", 2),
      record("three", 3)
    ]);
    live.start();
    const query = box(new URLSearchParams("tab=live&hide=Debug"));
    component = mount(LiveLogs, {
      target: document.body,
      props: {
        get query() {
          return query.value;
        },
        onquery: (next: URLSearchParams) => (query.value = next)
      }
    });
    await flush();
    expect(messages()).toEqual(["three", "two"]);

    const filter = document.querySelector<HTMLInputElement>('input[aria-label="Filter lines"]')!;
    filter.value = "two";
    filter.dispatchEvent(new Event("input", { bubbles: true }));
    filter.dispatchEvent(new KeyboardEvent("keydown", { key: "Enter", bubbles: true }));
    flushSync();
    expect(query.value.toString()).toBe("tab=live&hide=Debug&q=two");
    expect(messages()).toEqual(["two"]);

    // a line arriving while the filter is on is matched as it comes
    net.frame("logs.record", record("twofold", 4));
    await flush();
    expect(messages()).toEqual(["twofold", "two"]);

    const chip = (short: string) =>
      [...document.querySelectorAll("button")].find((b) => b.textContent?.includes(short))!;
    chip("DBG").click();
    flushSync();
    expect(query.value.toString()).toBe("tab=live&q=two");
    chip("DBG").click();
    flushSync();
    expect(query.value.toString()).toBe("tab=live&q=two&hide=Debug");

    // Alt shows only the level pressed
    chip("WRN").dispatchEvent(new MouseEvent("click", { altKey: true, bubbles: true }));
    flushSync();
    expect(query.value.get("tab")).toBe("live");
    expect(query.value.get("hide")).toBe("Verbose,Debug,Information,Error,Fatal");
  });
});
