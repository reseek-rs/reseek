<script lang="ts">
  import ArrowDownIcon from "@lucide/svelte/icons/arrow-down";
  import ArrowUpIcon from "@lucide/svelte/icons/arrow-up";

  import SelectAll from "#lib/components/ui/SelectAll.svelte";
  import { FILE_COLUMNS, type FileColumn } from "#lib/files/columns.js";
  import type { AllTick } from "#lib/lists/list.svelte.js";

  type FileSort = { id: FileColumn; dir: "asc" | "desc" };

  // the column headers over a tree's file rows, each a `columnheader` in the rows' grid, the
  // tick's holding Select all where the tree has a selection. A click on a column the tree sorts
  // by sorts by it, then turns its order around
  type Props = {
    columns: FileColumn[];
    all?: AllTick;
    /** the columns the tree sorts by */
    sortable?: FileColumn[];
    sort?: FileSort;
    onsort?: (sort: FileSort) => void;
  };

  let { columns, all, sortable = [], sort, onsort }: Props = $props();

  const pick = (id: FileColumn) =>
    onsort?.({ id, dir: sort?.id === id && sort.dir === "asc" ? "desc" : "asc" });
</script>

{#each columns as column (column)}
  {const dir = $derived(sort?.id === column ? sort.dir : null)}
  <span
    role="columnheader"
    aria-sort={dir === "asc" ? "ascending" : dir === "desc" ? "descending" : undefined}
    class={[
      (column === "size" || column === "length") && "pr-3 text-right",
      column === "tick" && "flex"
    ]}>
    {#if column === "tick" && all}
      <SelectAll {all} />
    {:else if sortable.includes(column)}
      <button
        type="button"
        class="-my-1.5 flex items-center gap-1 py-1.5 hover:text-fg"
        onclick={() => pick(column)}>
        {FILE_COLUMNS[column].label}
        {#if dir === "asc"}
          <ArrowUpIcon class="size-3" />
        {:else if dir === "desc"}
          <ArrowDownIcon class="size-3" />
        {/if}
      </button>
    {:else}
      <!-- the tick and the menu are named for assistive technology only -->
      <span class={[(column === "tick" || column === "menu") && "sr-only"]}>
        {FILE_COLUMNS[column].label}
      </span>
    {/if}
  </span>
{/each}
