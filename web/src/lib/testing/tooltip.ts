import { flushSync } from "svelte";
import { vi } from "vitest";

/**
 * The text the app's tooltip shows once a mouse rests on what `target` finds, null when none
 * opens, under fake timers with `TooltipHost` mounted. The pointer enters each element up to the
 * page first, as a browser's does, which wakes a dormant row
 */
export const hovered = async (target: () => Element) => {
  for (let at: Element | null = target(); at; at = at.parentElement) {
    at.dispatchEvent(new PointerEvent("pointerenter", { pointerType: "mouse" }));
  }
  flushSync();
  const element = target();
  element.dispatchEvent(new PointerEvent("pointerenter", { pointerType: "mouse" }));
  element.dispatchEvent(new PointerEvent("pointermove", { pointerType: "mouse", bubbles: true }));
  await vi.advanceTimersByTimeAsync(1_000);
  flushSync();
  const text = document.querySelector("[data-tooltip-content]")?.textContent ?? null;
  element.dispatchEvent(new PointerEvent("pointerleave", { pointerType: "mouse" }));
  await vi.advanceTimersByTimeAsync(1_000);
  flushSync();
  return text;
};
