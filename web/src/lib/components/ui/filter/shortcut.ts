import { FILTER } from "#lib/ui/bindings.js";
import { inLayer, isPressed, keepsKey, layerOpen } from "#lib/ui/keys.js";

/** every box `/` can go to, in the order they were registered */
const boxes = new Set<HTMLInputElement>();

/** how deep the nearest element holding both `box` and `focused` sits */
const nearness = (box: Element, focused: Element) => {
  let shared: Element | null = box;
  while (shared && !shared.contains(focused)) shared = shared.parentElement;
  let depth = 0;
  for (let up = shared; up; up = up.parentElement) depth++;
  return depth;
};

/**
 * the box `/` goes to: of those on screen, the one nearest what has focus, so each of two
 * lists takes its own. The first registered on a tie
 */
const shortcutTarget = () => {
  const focused = document.activeElement ?? document.body;
  let target: HTMLInputElement | undefined;
  let nearest = -1;
  for (const box of boxes) {
    // a box in a hidden panel has no layout and cannot take focus
    if (box.getClientRects().length === 0) continue;
    const near = nearness(box, focused);
    if (near > nearest) [target, nearest] = [box, near];
  }
  return target;
};

const shortcut = (e: KeyboardEvent) => {
  if (e.defaultPrevented || !isPressed(FILTER.focus, e) || keepsKey(e) || layerOpen()) return;
  const box = shortcutTarget();
  if (!box) return;
  e.preventDefault();
  box.focus();
  box.select();
};

/** Whether `/` can reach `box`: never one in a menu or a dialog, which takes the key while open */
export const shortcutReaches = (box: HTMLInputElement) => !inLayer(box);

/**
 * Lets `/` anywhere outside a field or a dialog go to `box` when it is the box on screen nearest
 * the focus. Gives back the function that takes it out again
 */
export const takeFilterShortcut = (box: HTMLInputElement) => {
  // in the capture phase, so a list's type-ahead never reads the key as a name
  if (!boxes.size) window.addEventListener("keydown", shortcut, { capture: true });
  boxes.add(box);
  return () => {
    boxes.delete(box);
    if (!boxes.size) window.removeEventListener("keydown", shortcut, { capture: true });
  };
};
