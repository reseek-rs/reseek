<script lang="ts">
  import XIcon from "@lucide/svelte/icons/x";
  import type { HTMLButtonAttributes } from "svelte/elements";

  // a filter in effect, which a press takes away
  type Props = HTMLButtonAttributes & { label: string };

  let { label, ...rest }: Props = $props();
</script>

<button
  type="button"
  class="inline-flex h-6 max-w-64 items-center gap-1 rounded-full border border-accent/40 bg-surface pr-1.5 pl-2.5 text-xs text-fg transition-colors duration-(--motion-fast) hover:border-accent"
  {...rest}>
  <span class="truncate">{label}</span><XIcon class="size-3 shrink-0" />
</button>
