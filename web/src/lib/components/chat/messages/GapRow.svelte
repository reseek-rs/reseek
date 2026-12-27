<script lang="ts">
  import type { Gap } from "#lib/chat/messages/messages.js";
  import Time from "#lib/components/ui/Time.svelte";
  import { sameDay } from "#lib/format.js";
  import { gapReason } from "#lib/wording.js";

  // a stretch of room history reseek wasn't there to receive
  let { gap }: { gap: Gap } = $props();

  // both ends on one day are written as times of day
  const way = $derived(gap.to && sameDay(gap.from, gap.to) ? "time" : "dateTime");
</script>

<p role="note" class="px-3 py-2 text-center text-xs text-fg-muted">
  Chat history unavailable from <Time at={gap.from} as={way} />
  {#if gap.to}to <Time at={gap.to} as={way} />{/if}
  ({gapReason(gap.reason)})
</p>
