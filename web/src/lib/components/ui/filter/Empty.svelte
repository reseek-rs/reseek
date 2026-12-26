<script lang="ts">
  import FunnelXIcon from "@lucide/svelte/icons/funnel-x";
  import type { Snippet } from "svelte";

  import Button from "#lib/components/ui/Button.svelte";
  import EmptyState from "#lib/components/ui/EmptyState.svelte";
  import { type ActiveFilter, clearThen, hiding, type Noun } from "#lib/lists/filtered.js";

  // where a list's rows would be when its filters hide every one, saying so and offering the
  // way back
  type Props = {
    filters: ActiveFilter[];
    /** everything the list holds; null for a list that counts only what matched */
    total: number | null;
    noun: Noun;
    /** gives focus to the list as it comes back */
    refocus: () => void;
    /** turns every filter off at once, where turning each off in turn does not */
    onclear?: () => void;
    /** more on what hides the rows, under Clear filters */
    children?: Snippet;
    class?: string;
  };

  let { filters, total, noun, refocus, onclear, children, class: className }: Props = $props();
</script>

<EmptyState icon={FunnelXIcon} title={hiding(total, noun)} class={className}>
  {#snippet action()}
    <div class="flex flex-col items-center gap-2">
      <Button variant="outline" onclick={() => void clearThen(filters, onclear, refocus)}>
        Clear filters
      </Button>
      {@render children?.()}
    </div>
  {/snippet}
</EmptyState>
