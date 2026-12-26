<script lang="ts">
  import ChevronRightIcon from "@lucide/svelte/icons/chevron-right";

  import { cn } from "#lib/ui/cn.js";

  // the mark on what opens and closes: it points right while closed and turns down while open
  let { open, class: className }: { open: boolean; class?: string } = $props();
</script>

<ChevronRightIcon
  class={cn(
    "size-4 shrink-0 transition-transform duration-(--motion-fast)",
    open && "rotate-90",
    className
  )} />
