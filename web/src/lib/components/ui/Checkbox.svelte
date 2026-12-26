<script lang="ts">
  import CheckIcon from "@lucide/svelte/icons/check";
  import MinusIcon from "@lucide/svelte/icons/minus";

  import { cn } from "#lib/ui/cn.js";

  type Props = {
    "checked": boolean;
    /** some but not all of what it stands for is checked */
    "indeterminate"?: boolean;
    "onCheckedChange"?: (checked: boolean) => void;
    "aria-label"?: string;
    "disabled"?: boolean;
    "class"?: string;
    /**
     * A list row's tick, in place of `onCheckedChange`: a click ticks the row, with Shift the rows
     * from the last one ticked, and Space ticks it alone
     */
    "ontick"?: (range: boolean) => void;
  };

  let {
    checked,
    indeterminate = false,
    onCheckedChange,
    ontick,
    class: className,
    ...rest
  }: Props = $props();

  /** What a press makes of it: a box part checked becomes checked */
  const toggled = () => (indeterminate ? true : !checked);
</script>

<!-- controlled: the caller decides what checking it does and passes the result back. The box is
     small to look at, so its ::after takes clicks a little past it. A plain button, since a list
     draws one for every row -->
<button
  type="button"
  role="checkbox"
  aria-checked={indeterminate ? "mixed" : checked}
  data-state={indeterminate ? "indeterminate" : checked ? "checked" : "unchecked"}
  class={cn(
    "relative inline-flex size-4 shrink-0 items-center justify-center rounded-[0.25rem] border border-input bg-surface align-middle text-accent-fg shadow-xs transition-colors duration-(--motion-fast) after:absolute after:-inset-x-1 after:-inset-y-1.5 disabled:opacity-50 data-[state=checked]:border-accent data-[state=checked]:bg-accent data-[state=indeterminate]:border-accent data-[state=indeterminate]:bg-accent",
    className
  )}
  {...rest}
  onclick={(e) => {
    // a row's tick takes the click, for its Shift
    if (ontick) ontick(e.shiftKey);
    else if (toggled() !== checked) onCheckedChange?.(toggled());
  }}
  onkeydown={(e) => {
    // Enter is the row's or the form's. Space ticks here, so the click a button makes of it on
    // release is kept from coming
    if (e.key === "Enter") e.preventDefault();
    if (e.key !== " ") return;
    e.preventDefault();
    if (toggled() === checked) return;
    if (ontick) ontick(false);
    else onCheckedChange?.(toggled());
  }}>
  {#if indeterminate}<MinusIcon class="size-3" />{:else if checked}<CheckIcon class="size-3" />{/if}
</button>
