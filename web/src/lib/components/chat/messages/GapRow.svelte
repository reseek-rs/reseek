<script lang="ts">
  import type { Gap } from "#lib/chat/messages/messages.js";
  import { dateTime, sameDay, shortTime } from "#lib/format.js";
  import { gapNotice } from "#lib/wording.js";

  // a stretch of room history reseek wasn't there to receive
  let { gap }: { gap: Gap } = $props();

  const within = $derived(!!gap.to && sameDay(gap.from, gap.to));
  const time = (iso: string) => (within ? shortTime(iso) : dateTime(iso));
  const span = $derived(
    gap.to ? `from ${time(gap.from)} to ${time(gap.to)}` : `from ${dateTime(gap.from)}`
  );
</script>

<p role="note" class="px-3 py-2 text-center text-xs text-fg-muted">{gapNotice(span, gap.reason)}</p>
