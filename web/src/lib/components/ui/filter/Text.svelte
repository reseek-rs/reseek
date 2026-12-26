<script lang="ts" module>
  /** How long after typing stops a filter's text applies */
  export const FILTER_SETTLE_MS = 150;

  /** every box mounted, in the order they were */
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
   * lists takes its own. The first mounted on a tie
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
</script>

<script lang="ts">
  import FunnelIcon from "@lucide/svelte/icons/funnel";
  import { untrack } from "svelte";

  import Input from "#lib/components/ui/Input.svelte";
  import type { Noun } from "#lib/lists/filtered.js";
  import { FILTER } from "#lib/ui/bindings.js";
  import { isPressed, keepsKey, keysAria, layerOpen } from "#lib/ui/keys.js";

  import { FILTERING } from "./tint";

  // the box that narrows a list to the rows holding what is typed: the text applies a moment
  // after typing stops, or on Enter, and `/` anywhere outside a field or a dialog goes to the
  // box on screen nearest the focus. Its chip in the summary is `typedFilter` of the same value
  type Props = {
    /** the text that applies; the box takes it whenever it changes from outside, as by a link */
    value: string;
    /** what the list holds, which the box says it filters: "Filter jobs" */
    noun: Noun;
    /** the box, for a list that gives it focus back */
    ref?: HTMLInputElement | null;
    /** the box's width and place in the layout */
    class?: string;
  };

  let { value = $bindable(), noun, ref = $bindable(null), class: className }: Props = $props();

  /** what is in the box, which becomes `value` once typing stops */
  let typed = $state(untrack(() => value));
  // a value bound to the address comes back after a navigation, so the box tells its own
  // texts, oldest first, from a change made elsewhere, and keeps what was typed since
  const sent: string[] = [];
  const apply = (text: string) => {
    if (text === (sent.at(-1) ?? value)) return;
    sent.push(text);
    value = text;
  };
  $effect.pre(() => {
    const applied = value;
    untrack(() => {
      const own = sent.indexOf(applied);
      if (own >= 0) {
        sent.splice(0, own + 1);
        return;
      }
      sent.length = 0;
      if (typed.trim() !== applied) typed = applied;
    });
  });
  $effect(() => {
    const text = typed.trim();
    const timer = setTimeout(() => apply(text), FILTER_SETTLE_MS);
    return () => clearTimeout(timer);
  });
  $effect(() => {
    if (!ref) return;
    const box = ref;
    boxes.add(box);
    return () => boxes.delete(box);
  });

  const label = $derived(`Filter ${noun[1]}`);

  const shortcut = (e: KeyboardEvent) => {
    if (e.defaultPrevented || !isPressed(FILTER.focus, e) || keepsKey(e) || layerOpen()) return;
    const box = shortcutTarget();
    if (!box) return;
    e.preventDefault();
    box.focus();
    box.select();
  };
</script>

<!-- in the capture phase, so a list's type-ahead never reads the key as a name -->
<svelte:window onkeydowncapture={shortcut} />

<Input
  type="search"
  icon={FunnelIcon}
  placeholder={label}
  aria-label={label}
  aria-keyshortcuts={keysAria(FILTER.focus)}
  wrapperClass={className ?? "w-full md:w-64"}
  class={value ? FILTERING : undefined}
  bind:ref
  bind:value={typed}
  onclear={() => apply("")}
  onkeydown={(e) => {
    if (e.key === "Enter") apply(typed.trim());
  }} />
