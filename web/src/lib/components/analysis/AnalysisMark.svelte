<script lang="ts">
  import UserIcon from "@lucide/svelte/icons/user";

  import { chipOf, type Mark, markHint } from "#lib/analysis/marks.js";
  import Badge from "#lib/components/ui/Badge.svelte";
  import Tooltip from "#lib/components/ui/Tooltip.svelte";

  // a file's analysis in a list: the user's judgment with a person beside it, or else the
  // analyzer's reading, its tooltip adding what the chip leaves out
  type Props = {
    mark: Mark | undefined;
    /** its tooltip waits for its row to wake, as `Tooltip`'s `dormant` */
    dormant?: boolean;
  };

  let { mark, dormant = false }: Props = $props();

  // the tooltip reads these lazily, and can do so after `mark` is gone but before the block below
  // is torn down, so they are worked out here and not from `mark` inside it
  const hint = $derived(mark && markHint(mark));
  const chip = $derived(mark && chipOf(mark));
  const judged = $derived(!!mark?.judgment);
</script>

{#if chip}
  <Tooltip text={hint} dense spoken {dormant}>
    {#snippet child({ props })}
      <Badge {...props} tone={chip.tone}>
        {#if judged}<UserIcon aria-hidden="true" />{/if}{chip.label}
      </Badge>
    {/snippet}
  </Tooltip>
{/if}
