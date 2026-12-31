import SunIcon from "@lucide/svelte/icons/sun";
import { flushSync, mount, unmount } from "svelte";
import { afterEach, describe, expect, it } from "vitest";

import Segmented from "./Segmented.svelte";

describe("a segmented control", () => {
  let component: ReturnType<typeof mount> | null = null;
  afterEach(() => {
    if (component) void unmount(component);
    component = null;
    document.body.replaceChildren();
    Reflect.deleteProperty(document, "elementFromPoint");
  });

  const show = (disabled = false, target: HTMLElement = document.body) => {
    component = mount(Segmented, {
      target,
      props: {
        options: [
          { id: "a", label: "First", icon: SunIcon, iconOnly: true },
          { id: "b", label: "Second" },
          { id: "c", label: "Third" }
        ],
        value: "a",
        label: "Choice",
        disabled
      }
    });
    flushSync();
    const items = [...document.querySelectorAll<HTMLElement>("[role=radio]")];
    // jsdom lays nothing out, so each option is a pixel wide and the rest of the page is empty
    Object.assign(document, { elementFromPoint: (x: number) => items[x] ?? null });
    return items;
  };

  /** sends a pointer event to what is at `x`, the page itself past the options */
  const point = (type: string, x: number, buttons = 1) => {
    (document.elementFromPoint(x, 0) ?? document.body).dispatchEvent(
      new PointerEvent(type, { bubbles: true, isPrimary: true, clientX: x, buttons })
    );
    flushSync();
  };
  const chosen = () => document.querySelector<HTMLElement>("[aria-checked=true]")?.dataset.value;

  it("names an icon-only option by its label", () => {
    const [first] = show();
    expect(first!.textContent?.trim()).toBe("");
    expect(first!.getAttribute("aria-label")).toBe("First");
  });

  it("chooses the option under a held pointer until it is let go", () => {
    const items = show();
    items[0]!.focus();
    point("pointerdown", 0);
    point("pointermove", 1);
    expect(chosen()).toBe("b");
    // off the track and back on
    point("pointermove", 9);
    expect(chosen()).toBe("b");
    point("pointermove", 2);
    expect(chosen()).toBe("c");
    // the arrow keys go on from here
    expect(document.activeElement).toBe(items[2]);
    point("pointerup", 2, 0);
    point("pointermove", 0);
    expect(chosen()).toBe("c");
  });

  it("leaves a press that stays on its option to the click", () => {
    const items = show();
    point("pointerdown", 1);
    point("pointermove", 1);
    // a swipe the browser takes over to scroll the page
    point("pointercancel", 1, 0);
    expect(chosen()).toBe("a");
    items[1]!.click();
    flushSync();
    expect(chosen()).toBe("b");
  });

  it("ignores a drag while disabled", () => {
    show(true);
    point("pointerdown", 0);
    point("pointermove", 1);
    expect(chosen()).toBe("a");
  });

  it("ignores a drag inside a disabled fieldset", () => {
    const fieldset = document.createElement("fieldset");
    fieldset.disabled = true;
    document.body.append(fieldset);
    show(false, fieldset);
    point("pointerdown", 0);
    point("pointermove", 1);
    expect(chosen()).toBe("a");
    // a form that unlocks under a held pointer, as when a save ends
    fieldset.disabled = false;
    point("pointermove", 1);
    expect(chosen()).toBe("a");
  });
});
