<script lang="ts">
  import Time from "#lib/components/ui/Time.svelte";

  // the time cell of an activity log's line, with the date before today
  let { at }: { at: string } = $props();
</script>

<span role="gridcell" class="pt-0.5 text-xs whitespace-nowrap text-fg-muted tabular-nums">
  <Time {at} as="chat" />
</span>
