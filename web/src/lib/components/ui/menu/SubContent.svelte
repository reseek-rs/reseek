<script lang="ts">
  import { DropdownMenu } from "bits-ui";

  import { cn } from "#lib/ui/cn.js";
  import { safeArea } from "#lib/ui/safearea.svelte.js";

  // the menu starts at the top of the item that opened it, where bits-ui would center it on
  // that item. its padding and border, 4px and 1px, sit above its first item, so raised by them
  // the two items are level
  let {
    class: className,
    align = "start",
    alignOffset = -5,
    ...rest
  }: DropdownMenu.SubContentProps = $props();
</script>

<!-- in a portal like the menu it opens from: inside that menu it would be cut at its edges -->
<DropdownMenu.Portal>
  <DropdownMenu.SubContent
    {align}
    {alignOffset}
    collisionPadding={safeArea.padding(0)}
    class={cn(
      "z-50 max-h-(--bits-dropdown-menu-content-available-height) max-w-(--bits-dropdown-menu-content-available-width) min-w-32 origin-(--bits-dropdown-menu-content-transform-origin) overflow-y-auto rounded-control border bg-overlay p-1 text-fg shadow-raised outline-none data-[state=closed]:animate-popover-out data-[state=open]:animate-popover-in",
      className
    )}
    {...rest} />
</DropdownMenu.Portal>
