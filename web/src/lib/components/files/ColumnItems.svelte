<script lang="ts">
  import * as Menu from "#lib/components/ui/menu/menu.js";

  // the items of a Columns menu: which of a list's optional columns show
  type Props = {
    /** the columns that can be shown or hidden, in their order */
    columns: { id: string; label: string; visible: boolean }[];
    ontoggle: (id: string, visible: boolean) => void;
  };

  let { columns, ontoggle }: Props = $props();
</script>

{#each columns as column (column.id)}
  <Menu.CheckboxItem
    checked={column.visible}
    closeOnSelect={false}
    onCheckedChange={(on) => ontoggle(column.id, on)}>
    {column.label}
  </Menu.CheckboxItem>
{/each}
