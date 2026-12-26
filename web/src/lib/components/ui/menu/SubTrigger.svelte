<script lang="ts">
  import ChevronRightIcon from "@lucide/svelte/icons/chevron-right";
  import { DropdownMenu } from "bits-ui";

  import { itemClass } from "./Item.svelte";

  let { children, ...rest }: Omit<DropdownMenu.SubTriggerProps, "class" | "child"> = $props();
</script>

<!-- an item that opens a menu beside it, which its chevron says -->
<DropdownMenu.SubTrigger
  class={[itemClass, "justify-between gap-6 data-[state=open]:bg-hover"]}
  {...rest}>
  {@render children?.()}
  <ChevronRightIcon class="size-4 text-fg-muted" />
</DropdownMenu.SubTrigger>
