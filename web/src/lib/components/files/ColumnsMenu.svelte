<script lang="ts">
  import Columns3Icon from "@lucide/svelte/icons/columns-3";
  import type { ComponentProps } from "svelte";

  import Button from "#lib/components/ui/Button.svelte";
  import * as Menu from "#lib/components/ui/menu/menu.js";

  import ColumnItems from "./ColumnItems.svelte";

  // a list layout's Columns menu: which of its optional columns show, and a reset of its view
  type Props = ComponentProps<typeof ColumnItems> & {
    /** puts the list's columns, widths and sort back as they start */
    onreset: () => void;
  };

  let { columns, ontoggle, onreset }: Props = $props();
</script>

<Menu.Root>
  <Menu.Trigger>
    {#snippet child({ props })}
      <Button icon="start" {...props} variant="outline" size="sm"><Columns3Icon />Columns</Button>
    {/snippet}
  </Menu.Trigger>
  <Menu.Content align="start" class="min-w-48">
    <ColumnItems {columns} {ontoggle} />
    <Menu.Separator />
    <Menu.Item onSelect={onreset}>Reset view</Menu.Item>
  </Menu.Content>
</Menu.Root>
