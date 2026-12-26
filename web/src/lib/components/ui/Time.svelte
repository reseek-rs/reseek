<script lang="ts">
  import Tooltip from "#lib/components/ui/Tooltip.svelte";
  import {
    ago,
    chatTime,
    dateTime,
    exactTime,
    formatDate,
    formatDay,
    shortDate,
    shortTime
  } from "#lib/format.js";
  import { logTime } from "#lib/system/logs.js";
  import { clock } from "#lib/ui/clock.svelte.js";

  type Way = "ago" | "chat" | "dateTime" | "date" | "time" | "full" | "day" | "log";

  const WAYS: Record<Way, (at: string, now: number) => string> = {
    /** "3 minutes ago", kept current */
    ago,
    /** the time of day for today, with the date before today */
    chat: chatTime,
    /** "Mar 14, 09:05" */
    dateTime,
    /** "Mar 14" */
    date: shortDate,
    /** "09:05" */
    time: (at: string) => shortTime(at),
    /** the date and the time to the second */
    full: (at: string) => formatDate(at),
    /** the day written out */
    day: (at: string) => formatDay(at),
    /** "09:05:01", after the day when it is not today's */
    log: logTime
  };

  type Props = {
    at: string;
    /** how the instant is written. its tooltip is the exact time whichever this is */
    as?: Way;
    /** as `Tooltip`'s: the tooltip waits until its line wakes, in a long list */
    dormant?: boolean;
    class?: string;
  };

  // the one way an instant is put on the page: written short, with the exact time on hover
  let { at, as = "ago", dormant = false, class: className }: Props = $props();
</script>

<Tooltip text={exactTime(at)} dense {dormant}>
  {#snippet child({ props })}
    <time {...props} datetime={at} class={className}>{WAYS[as](at, clock.now)}</time>
  {/snippet}
</Tooltip>
