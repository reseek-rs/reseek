<script lang="ts" module>
  /** How long after typing stops a filter's text applies */
  export const FILTER_SETTLE_MS = 150;
</script>

<script lang="ts">
  import FunnelIcon from "@lucide/svelte/icons/funnel";
  import { untrack } from "svelte";

  import Input from "#lib/components/ui/Input.svelte";
  import type { Noun } from "#lib/lists/filtered.js";
  import { FILTER } from "#lib/ui/bindings.js";
  import { keysAria } from "#lib/ui/keys.js";

  import { shortcutReaches, takeFilterShortcut } from "./shortcut";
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
    /** a key pressed in the box, once Enter has applied what was typed */
    onkeydown?: (e: KeyboardEvent) => void;
  };

  let {
    value = $bindable(),
    noun,
    ref = $bindable(null),
    class: className,
    onkeydown
  }: Props = $props();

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
  const reached = $derived(!!ref && shortcutReaches(ref));
  $effect(() => {
    if (ref && reached) return takeFilterShortcut(ref);
  });

  const label = $derived(`Filter ${noun[1]}`);
</script>

<Input
  type="search"
  icon={FunnelIcon}
  placeholder={label}
  aria-label={label}
  aria-keyshortcuts={reached ? keysAria(FILTER.focus) : undefined}
  wrapperClass={className ?? "w-full md:w-64"}
  class={value ? FILTERING : undefined}
  bind:ref
  bind:value={typed}
  onclear={() => apply("")}
  onkeydown={(e) => {
    if (e.key === "Enter") apply(typed.trim());
    onkeydown?.(e);
  }} />
