<script lang="ts">
  import type { Gap } from "#lib/chat/messages/messages.js";
  import Time from "#lib/components/ui/Time.svelte";
  import { sameDay } from "#lib/format.js";
  import { gapReason } from "#lib/wording.js";

  // a stretch of room history reseek wasn't there to receive
  let { gap }: { gap: Gap } = $props();

  // both ends on one day are written as times of day
  const way = $derived(gap.endedAt && sameDay(gap.startedAt, gap.endedAt) ? "time" : "dateTime");
</script>

<p role="note" class="px-3 py-2 text-center text-xs text-fg-muted">
  Chat history unavailable from <Time at={gap.startedAt} as={way} />
  {#if gap.endedAt}to <Time at={gap.endedAt} as={way} />{/if}
  ({gapReason(gap.reason)})
</p>
