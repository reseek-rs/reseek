import { SvelteSet } from "svelte/reactivity";

/**
 * A row's `onpointerenter` that calls `wake` for a mouse or a pen, for a row whose tooltips are
 * dormant until then (`Tooltip`'s `dormant`). A touch shows no tooltip, and waking them would
 * replace the element it landed on before its pointerdown, which the browser then sends nowhere,
 * losing a long press
 */
export const wakeOnPointer = (wake: () => void) => (e: PointerEvent) => {
  if (e.pointerType !== "touch") wake();
};

/**
 * The rows of a windowed list that a mouse or a pen has come to, by key, whose tooltips are then
 * mounted. A row that leaves the window sleeps again, so only rows drawn are ever awake
 */
export class Woken {
  #keys = new SvelteSet<string>();

  /** Whether the row's tooltips still wait, for `Tooltip`'s `dormant` */
  dormant(key: string): boolean {
    return !this.#keys.has(key);
  }

  /** The row's `onpointerenter` */
  onenter(key: string) {
    return wakeOnPointer(() => this.#keys.add(key));
  }

  /** Lets every row sleep again but those with the keys in `drawn` */
  keep(drawn: string[]) {
    if (!this.#keys.size) return;
    const on = new Set(drawn);
    for (const key of this.#keys) if (!on.has(key)) this.#keys.delete(key);
  }
}
