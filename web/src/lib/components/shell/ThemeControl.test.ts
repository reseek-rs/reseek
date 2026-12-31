import { userPrefersMode } from "mode-watcher";
import { flushSync, mount, unmount } from "svelte";
import { afterEach, expect, it } from "vitest";

import ThemeControl from "./ThemeControl.svelte";

let component: ReturnType<typeof mount> | null = null;
afterEach(() => {
  if (component) void unmount(component);
  component = null;
  document.body.replaceChildren();
  userPrefersMode.current = "system";
});

it("steps through the themes from the collapsed button", () => {
  userPrefersMode.current = "light";
  component = mount(ThemeControl, { target: document.body, props: { collapsed: true } });
  const button = document.querySelector("button")!;
  const seen = [button.getAttribute("aria-label")];
  for (let press = 0; press < 3; press++) {
    button.click();
    flushSync();
    seen.push(button.getAttribute("aria-label"));
  }
  expect(seen).toEqual(["Theme: Light", "Theme: Dark", "Theme: System", "Theme: Light"]);
});
