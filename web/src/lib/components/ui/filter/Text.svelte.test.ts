import { flushSync, mount, unmount } from "svelte";
import { afterEach, describe, expect, it, vi } from "vitest";

import { press } from "#lib/testing/keys.js";

import Text, { FILTER_SETTLE_MS } from "./Text.svelte";

describe("a filter box", () => {
  let component: ReturnType<typeof mount> | null = null;
  let others: ReturnType<typeof mount>[] = [];
  afterEach(() => {
    if (component) unmount(component);
    component = null;
    for (const other of others) unmount(other);
    others = [];
    document.body.innerHTML = "";
    vi.useRealTimers();
    vi.restoreAllMocks();
  });

  // jsdom lays nothing out, so a box on screen is one given a box of layout here
  const onScreen = (box: HTMLInputElement) =>
    vi.spyOn(box, "getClientRects").mockReturnValue([new DOMRect()] as unknown as DOMRectList);

  const start = (value = "") => {
    vi.useFakeTimers();
    const props = $state({ value, noun: ["job", "jobs"] as const });
    component = mount(Text, { target: document.body, props });
    flushSync();
    const box = document.querySelector<HTMLInputElement>('input[aria-label="Filter jobs"]')!;
    return { props, box };
  };
  const type = (box: HTMLInputElement, text: string) => {
    box.value = text;
    box.dispatchEvent(new Event("input", { bubbles: true }));
    flushSync();
  };
  const wait = (ms: number) => {
    vi.advanceTimersByTime(ms);
    flushSync();
  };

  it("applies what is typed once typing stops", () => {
    const { props, box } = start();
    type(box, "ja");
    wait(FILTER_SETTLE_MS - 1);
    type(box, "jazz ");
    wait(FILTER_SETTLE_MS - 1);
    expect(props.value).toBe("");
    wait(1);
    expect(props.value).toBe("jazz");
  });

  it("takes text set from outside over what waits to apply", () => {
    const { props, box } = start("old");
    expect(box.value).toBe("old");
    type(box, "typed");
    props.value = "";
    flushSync();
    expect(box.value).toBe("");
    wait(FILTER_SETTLE_MS);
    expect(props.value).toBe("");
  });

  it("applies nothing once the list is gone", () => {
    const { props, box } = start();
    type(box, "late");
    unmount(component!);
    component = null;
    wait(FILTER_SETTLE_MS);
    expect(props.value).toBe("");
  });

  it("keeps what is typed while its applied text is still on its way back", () => {
    vi.useFakeTimers();
    const held = $state({ value: "" });
    const props = {
      get value() {
        return held.value;
      },
      // as a value bound to the address, which lands after the navigation
      set value(text: string) {
        setTimeout(() => (held.value = text), 5);
      },
      noun: ["job", "jobs"] as const
    };
    component = mount(Text, { target: document.body, props });
    flushSync();
    const box = document.querySelector<HTMLInputElement>('input[aria-label="Filter jobs"]')!;

    type(box, "ja");
    wait(FILTER_SETTLE_MS);
    type(box, "jaz");
    wait(5);
    expect(held.value).toBe("ja");
    expect(box.value).toBe("jaz");
    wait(FILTER_SETTLE_MS + 5);
    expect(held.value).toBe("jaz");
    expect(box.value).toBe("jaz");
  });

  it("takes focus on / from the page and a list, never from a field or under a dialog", () => {
    const { box } = start();
    onScreen(box);
    document.body.insertAdjacentHTML(
      "beforeend",
      `<div role="grid" tabindex="0" id="list"></div><input id="other" />`
    );
    const list = document.getElementById("list")!;
    const other = document.getElementById("other")!;

    other.focus();
    expect(press(other, "/").defaultPrevented).toBe(false);
    expect(document.activeElement).toBe(other);

    list.focus();
    expect(press(list, "/").defaultPrevented).toBe(true);
    expect(document.activeElement).toBe(box);

    list.focus();
    document.body.insertAdjacentHTML("beforeend", `<div role="dialog" data-state="open"></div>`);
    expect(press(list, "/").defaultPrevented).toBe(false);
    expect(document.activeElement).toBe(list);
  });

  it("names / as its shortcut only where the key can reach it", () => {
    const { box } = start();
    expect(box.getAttribute("aria-keyshortcuts")).toBe("/");
    document.body.insertAdjacentHTML("beforeend", `<div role="dialog" id="dialog"></div>`);
    const dialog = document.getElementById("dialog")!;
    others = [mount(Text, { target: dialog, props: { value: "", noun: ["room", "rooms"] } })];
    flushSync();
    expect(dialog.querySelector("input")!.hasAttribute("aria-keyshortcuts")).toBe(false);
  });

  it("leaves / to the box on screen nearest the focus", () => {
    document.body.innerHTML = `<div id="a"><div role="grid" tabindex="0"></div></div><div id="b"><div role="grid" tabindex="0"></div></div>`;
    const [a, b] = ["a", "b"].map((id) => document.getElementById(id)!);
    const noun = ["job", "jobs"] as const;
    others = [
      mount(Text, { target: a, props: { value: "", noun } }),
      mount(Text, { target: b, props: { value: "", noun } })
    ];
    flushSync();
    const [boxA, boxB] = [a, b].map((list) => list.querySelector("input")!);
    const [listA, listB] = [a, b].map((list) => list.querySelector<HTMLElement>("[role=grid]")!);

    // the first box mounted is in a hidden panel
    onScreen(boxB);
    listB.focus();
    expect(press(listB, "/").defaultPrevented).toBe(true);
    expect(document.activeElement).toBe(boxB);

    onScreen(boxA);
    listB.focus();
    press(listB, "/");
    expect(document.activeElement).toBe(boxB);
    listA.focus();
    press(listA, "/");
    expect(document.activeElement).toBe(boxA);
  });
});
