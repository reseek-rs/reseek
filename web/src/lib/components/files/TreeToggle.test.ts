import { flushSync, mount, unmount } from "svelte";
import { afterEach, expect, it, vi } from "vitest";

import { Expansion } from "#lib/tree/expansion.svelte.js";

import TreeToggle from "./TreeToggle.svelte";

let component: ReturnType<typeof mount> | null = null;
afterEach(() => {
  if (component) void unmount(component);
  component = null;
  document.body.replaceChildren();
});

it("tells what a click did: opened a closed folder, then closed it", () => {
  const ontoggle = vi.fn();
  component = mount(TreeToggle, {
    target: document.body,
    props: { expansion: new Expansion(false), key: "music", name: "music", ontoggle }
  });
  const button = document.querySelector("button")!;
  button.click();
  flushSync();
  button.click();
  expect(ontoggle.mock.calls).toEqual([
    [true, ["music"]],
    [false, ["music"]]
  ]);
});
