import { flushSync, mount, unmount } from "svelte";
import { afterEach, expect, it } from "vitest";

import Menu from "./Menu.svelte";

let component: ReturnType<typeof mount> | null = null;
afterEach(() => {
  if (component) unmount(component);
  component = null;
  document.body.innerHTML = "";
});

it("names the filter and how many are picked, as a screen reader reads it", () => {
  const props = $state({
    label: "Type",
    options: [
      { value: "a", label: "A" },
      { value: "b", label: "B" }
    ],
    chosen: [] as string[],
    onchosen: (chosen: string[]) => (props.chosen = chosen)
  });
  component = mount(Menu, { target: document.body, props });
  flushSync();
  const button = document.querySelector("button")!;
  expect(button.textContent?.trim()).toBe("Type");
  props.chosen = ["a"];
  flushSync();
  expect(button.textContent?.trim()).toBe("Type (1)");
});
