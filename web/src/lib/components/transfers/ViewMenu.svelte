<script lang="ts">
  import ChevronDownIcon from "@lucide/svelte/icons/chevron-down";

  import ColumnItems from "#lib/components/files/ColumnItems.svelte";
  import SortItems from "#lib/components/files/SortItems.svelte";
  import Button from "#lib/components/ui/Button.svelte";
  import * as Menu from "#lib/components/ui/menu/menu.js";
  import { type Layout, LAYOUTS } from "#lib/lists/layout.js";
  import { COLUMNS, columnsFor } from "#lib/transfers/grid/columns.js";
  import { defaults, type ViewSettings } from "#lib/transfers/grid/settings.svelte.js";
  import { type GroupBy, groupingOf, type SortKey } from "#lib/transfers/grid/view.js";
  import type { Direction } from "#lib/transfers/states.js";
  import type { Expansion } from "#lib/tree/expansion.svelte.js";
  import { viewport } from "#lib/ui/viewport.svelte.js";

  // everything that changes how the transfers show, in one menu: a toolbar has no room for each
  // as a button of its own
  type Props = {
    direction: Direction;
    settings: ViewSettings;
    /** which groups of the tree layout are open */
    expansion: Expansion;
  };

  let { direction, settings, expansion }: Props = $props();

  const tree = $derived(settings.layout === "tree");

  const GROUPINGS: { id: GroupBy; label: string }[] = $derived([
    { id: "user", label: "User \u203a folder" },
    { id: "folder", label: "Folder" },
    ...(direction === "download" ? [{ id: "job" as const, label: "Queued together" }] : [])
  ]);

  // every order a column header can sort by, named after the first column that sorts by it; not
  // the user while each user is a group, inside which their order has no effect, as the table
  // hides that column then
  const SORTS = $derived(
    columnsFor(direction)
      .flatMap((c) => (c.sort ? [{ id: c.sort, label: c.label }] : []))
      .filter((s, i, all) => all.findIndex((o) => o.id === s.id) === i)
      .filter((s) => !(s.id === "user" && groupingOf(settings) === "user"))
  );
</script>

<Menu.Root>
  <Menu.Trigger>
    {#snippet child({ props })}
      <Button icon="end" {...props} variant="outline" size="sm">View<ChevronDownIcon /></Button>
    {/snippet}
  </Menu.Trigger>
  <Menu.Content align="start" class="min-w-48">
    <!-- the values bits-ui gives back are only their ids -->
    <Menu.RadioGroup
      aria-label="Layout"
      bind:value={() => settings.layout, (id) => (settings.layout = id as Layout)}>
      {#each LAYOUTS as layout (layout.id)}
        <Menu.RadioItem value={layout.id} closeOnSelect={false}>
          <span class="flex items-center gap-2"><layout.icon />{layout.label}</span>
        </Menu.RadioItem>
      {/each}
    </Menu.RadioGroup>
    {#if tree}
      <Menu.Separator />
      <Menu.Label>Group by</Menu.Label>
      <Menu.RadioGroup
        aria-label="Group by"
        bind:value={() => settings.groupBy, (id) => (settings.groupBy = id as GroupBy)}>
        {#each GROUPINGS as g (g.id)}
          <Menu.RadioItem value={g.id} closeOnSelect={false}>{g.label}</Menu.RadioItem>
        {/each}
      </Menu.RadioGroup>
    {/if}
    <Menu.Separator />
    <Menu.Sub>
      <Menu.SubTrigger>Sort by</Menu.SubTrigger>
      <Menu.SubContent class="min-w-48">
        <SortItems
          options={SORTS}
          sort={settings.sort}
          onsort={(sort) => (settings.sort = { id: sort.id as SortKey, dir: sort.dir })} />
      </Menu.SubContent>
    </Menu.Sub>
    <!-- a phone shows a fixed few columns, so it has nothing to choose -->
    {#if !viewport.phone}
      <Menu.Sub>
        <Menu.SubTrigger>Columns</Menu.SubTrigger>
        <Menu.SubContent class="min-w-48">
          <ColumnItems
            columns={settings.columns.flatMap((column) => {
              const known = COLUMNS.find((c) => c.id === column.id);
              return known && !known.always
                ? [{ id: column.id, label: known.label, visible: column.visible }]
                : [];
            })}
            ontoggle={(id, visible) =>
              (settings.columns.find((c) => c.id === id)!.visible = visible)
            } />
        </Menu.SubContent>
      </Menu.Sub>
    {/if}
    {#if tree}
      <Menu.Separator />
      <Menu.Item onSelect={() => expansion.reset(true)}>Expand all</Menu.Item>
      <Menu.Item onSelect={() => expansion.reset(false)}>Collapse all</Menu.Item>
    {/if}
    <Menu.Separator />
    <Menu.Item onSelect={() => Object.assign(settings, defaults(direction))}>Reset view</Menu.Item>
  </Menu.Content>
</Menu.Root>
