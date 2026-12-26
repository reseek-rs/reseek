<script lang="ts">
  import type { Noun } from "#lib/lists/filtered.js";
  import { PAGE_SIZES, pageCount, type Place, rangeText, resized } from "#lib/lists/pages.js";

  import Pagination from "./Pagination.svelte";
  import Select from "./Select.svelte";

  // under a list the daemon pages: which rows show, the page size and the pager. Nothing while
  // every row fits on the smallest page
  type Props = {
    place: Place;
    /** how many rows the whole list holds */
    total: number;
    noun: Noun;
    onplace: (place: Place) => void;
  };

  let { place, total, noun, onplace }: Props = $props();
</script>

{#if total > PAGE_SIZES[0]}
  <div class="flex flex-wrap items-center gap-x-4 gap-y-2">
    <span class="text-sm text-fg-muted tabular-nums">{rangeText(place, total, noun)}</span>
    <div class="ml-auto flex flex-wrap items-center gap-inline">
      <Select
        class="h-control-sm w-32"
        aria-label="Page size"
        bind:value={() => place.size, (size) => onplace(resized(place, size))}
        options={PAGE_SIZES.map((n) => ({ value: n, label: `${n} per page` }))} />
      <Pagination
        page={place.page}
        pages={pageCount(total, place.size)}
        onpage={(page) => onplace({ page, size: place.size })} />
    </div>
  </div>
{/if}
