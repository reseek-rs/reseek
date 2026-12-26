<script lang="ts">
  import type { Snippet } from "svelte";

  import { plural } from "#lib/format.js";
  import type { ActiveFilter, Noun } from "#lib/lists/filtered.js";
  import { cn } from "#lib/ui/cn.js";

  // a list's toolbar, in the order every list keeps: the text box, the filters, the view
  // controls, then at the right end how many rows the list holds and the actions on it. The
  // count gives way to the summary below while a filter is on
  type Props = {
    filters: ActiveFilter[];
    /** how many rows the list holds, null until it is known */
    total: number | null;
    noun: Noun;
    /** the `Filter.Text` box */
    text?: Snippet;
    /** the chips and menus that narrow the list, in a `Filter.Panel` */
    children?: Snippet;
    /** what changes how the list shows: sort, layout, columns */
    view?: Snippet;
    actions?: Snippet;
    /** the toolbar, for a list that gives focus back to one of its controls */
    ref?: HTMLElement | null;
    class?: string;
  };

  let {
    filters,
    total,
    noun,
    text,
    children,
    view,
    actions,
    ref = $bindable(null),
    class: className
  }: Props = $props();
</script>

<div bind:this={ref} class={cn("flex flex-wrap items-center gap-inline", className)}>
  {@render text?.()}
  {@render children?.()}
  {@render view?.()}
  <div class="ml-auto flex flex-wrap items-center justify-end gap-inline">
    {#if total !== null && !filters.length}
      <span class="text-sm text-fg-muted tabular-nums">{plural(total, ...noun)}</span>
    {/if}
    {@render actions?.()}
  </div>
</div>
