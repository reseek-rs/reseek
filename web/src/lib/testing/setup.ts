import { beforeEach } from "vitest";

import { installMedia } from "./media";

// jsdom lays nothing out and has no scrollIntoView; lists call it to keep the focused row in view
Element.prototype.scrollIntoView = function () {};
// nor ResizeObserver, which `bind:clientWidth` and the message list measuring its lines use
globalThis.ResizeObserver ??= class {
  observe() {}
  unobserve() {}
  disconnect() {}
};
// nor getAnimations, which `animate:flip` asks of an item leaving a keyed list
Element.prototype.getAnimations ??= function () {
  return [];
};
// nor animate, which svelte calls to set a leaving element's last frame even for a transition
// that takes no time. the stub ends at once, as there is nothing to draw
Element.prototype.animate ??= function () {
  const animation = {
    playState: "finished",
    effect: null,
    onfinish: null as (() => void) | null,
    cancel() {
      animation.onfinish = null;
    }
  };
  queueMicrotask(() => animation.onfinish?.());
  return animation as unknown as Animation;
};
// and gives every box no height, so a virtual list would draw no lines: its scroll box, a grid,
// tree, treegrid or log, reports the height of a screen
const clientHeight = Object.getOwnPropertyDescriptor(Element.prototype, "clientHeight")!;
Object.defineProperty(Element.prototype, "clientHeight", {
  configurable: true,
  get(this: Element) {
    return ["grid", "tree", "treegrid", "log"].includes(this.getAttribute("role") ?? "")
      ? 600
      : clientHeight.get!.call(this);
  }
});
// nor matchMedia, which reduced motion and the narrow layout are read with
installMedia();
// jsdom works out :focus-visible from the last key or mouse event the window saw, which the test
// before would leave behind: each test starts as after a press, and moves focus with the keys
// through `focusByKeys` where it means to
beforeEach(() => {
  (document.activeElement as HTMLElement | null)?.blur?.();
  window.dispatchEvent(new MouseEvent("mousedown"));
});
