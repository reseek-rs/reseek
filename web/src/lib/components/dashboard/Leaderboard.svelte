<script lang="ts" module>
  import { gridView } from "#lib/lists/table.svelte.js";

  /** the leaderboard's column widths, kept in this browser; its sort is the range's */
  const view = gridView("reseek.dashboard.leaderboard", [], { id: "count", dir: "desc" });
</script>

<script lang="ts">
  import DownloadIcon from "@lucide/svelte/icons/download";
  import UploadIcon from "@lucide/svelte/icons/upload";
  import { untrack } from "svelte";

  import type { Schemas } from "#lib/api/client.js";
  import Button from "#lib/components/ui/Button.svelte";
  import EmptyRow from "#lib/components/ui/EmptyRow.svelte";
  import GridHeader from "#lib/components/ui/GridHeader.svelte";
  import Segmented from "#lib/components/ui/Segmented.svelte";
  import Spinner from "#lib/components/ui/Spinner.svelte";
  import Tooltip from "#lib/components/ui/Tooltip.svelte";
  import Username from "#lib/components/users/Username.svelte";
  import { type RangeLabel, reports, TOP, type Window } from "#lib/dashboard/reports.js";
  import {
    columnWidth,
    formatBytes,
    formatCount,
    formatSpeed,
    plural,
    WIDEST
  } from "#lib/format.js";
  import { Grid, type GridColumn, keptIn } from "#lib/lists/table.svelte.js";
  import { rem, viewport } from "#lib/ui/viewport.svelte.js";
  import { reach, USER_ACTIONS } from "#lib/users/actions.js";

  // who moved the most with us each way, by count, bytes or speed
  let { span, range }: { span: Window; range: RangeLabel } = $props();

  type Entry = Schemas["LeaderboardEntry"];
  type Sort = Schemas["LeaderboardSort"];

  /** the column last clicked, for the range it was clicked in */
  let picked = $state<{ range: RangeLabel; by: Sort } | null>(null);
  // a new range starts over at Count; a background reload of the same range keeps the column
  const sortBy = $derived(picked?.range === range ? picked.by : "count");
  /** null until the first answer, when a table with no lines is not yet an empty one */
  let rows = $state.raw<{ download: Entry[]; upload: Entry[] } | null>(null);
  let loading = $state(true);
  let error = $state("");

  // a newer sort or range makes an older answer moot
  let asked = 0;
  $effect(() => {
    const w = span;
    const by = sortBy;
    const at = ++asked;
    untrack(async () => {
      loading = true;
      const [down, up] = await Promise.all([
        reports.leaderboard(w, "download", by),
        reports.leaderboard(w, "upload", by)
      ]);
      if (at !== asked) return;
      loading = false;
      // a failed load keeps the rows shown before
      if (!down.ok) error = down.error;
      else if (!up.ok) error = up.error;
      else {
        rows = { download: down.data.items, upload: up.data.items };
        error = "";
      }
    });
  });

  /** the columns the header can sort by, as the daemon orders the board */
  const FIGURES: Sort[] = ["count", "totalBytes", "averageSpeed"];
  /** the figures a phone keeps, for the switch that sorts where the header can't show */
  const SORTS = [
    { id: "count" as const, label: "Files" },
    { id: "totalBytes" as const, label: "Size" }
  ];
  /**
   * a table narrower than this, about a name's room beside the figures, puts the figures under
   * the name and moves the header's sorting into a switch by the title. In rem, so it follows
   * the text
   */
  const NARROW_REM = 19;

  // each figure's column holds the widest value its formatter writes, and the name gives way. A
  // phone leaves out the speed and the browse button, the name's menu having Browse shares
  const COLUMNS: GridColumn<Entry>[] = [
    { id: "rank", label: "#", width: "2.5rem", end: true, fixed: true },
    { id: "user", label: "Username", width: "6rem", grow: true },
    {
      id: "count",
      label: "Files",
      width: columnWidth(WIDEST.count),
      end: true,
      sortable: true,
      descFirst: true
    },
    {
      id: "totalBytes",
      label: "Size",
      hint: "Total size",
      width: columnWidth(WIDEST.size),
      end: true,
      sortable: true,
      descFirst: true
    },
    {
      id: "averageSpeed",
      label: "Speed",
      hint: "Average speed",
      width: columnWidth(WIDEST.speed),
      end: true,
      sortable: true,
      descFirst: true
    },
    { id: "actions", label: USER_ACTIONS.shares.label, width: "3rem", quiet: true, fixed: true }
  ];
  const DIRECTIONS = [
    {
      direction: "download" as const,
      title: `Top ${TOP} downloaded from`,
      noun: "downloads",
      Icon: DownloadIcon
    },
    {
      direction: "upload" as const,
      title: `Top ${TOP} uploaded to`,
      noun: "uploads",
      Icon: UploadIcon
    }
  ];
  type Direction = (typeof DIRECTIONS)[number]["direction"];

  /** each table's width, which says whether it is narrow */
  const widths = $state<Record<Direction, number>>({ download: 0, upload: 0 });
  const narrow = (d: Direction) => widths[d] > 0 && widths[d] < NARROW_REM * rem.px;
  const columnsOf = (d: Direction) =>
    COLUMNS.flatMap((c) => {
      if (narrow(d) && FIGURES.includes(c.id as Sort)) return [];
      if (viewport.phone && (c.id === "averageSpeed" || c.id === "actions")) return [];
      return [c.id];
    });
  const grids = Object.fromEntries(
    DIRECTIONS.map(({ direction }) => [
      direction,
      new Grid<Entry>({
        columns: () => COLUMNS,
        data: () => rows?.[direction] ?? [],
        ...keptIn(view),
        // the board only ranks from the most, so a header sorts by its column, largest first
        sort: () => ({ id: sortBy, dir: "desc" }),
        setSort: (next) => (picked = { range, by: (next?.id as Sort | undefined) ?? "count" }),
        shown: () => columnsOf(direction),
        presorted: true
      })
    ])
  ) as Record<Direction, Grid<Entry>>;
</script>

{#if error}<p class="text-sm text-danger">{error}</p>{/if}
<!-- the two tables sit side by side only where each gets 28rem, room for its figures and a
     name; in rem, so a larger text size needs a wider screen before they do -->
<div class="grid grid-cols-[repeat(auto-fit,minmax(min(100%,28rem),1fr))] gap-section">
  {#each DIRECTIONS as table (table.direction)}
    {const grid = $derived(grids[table.direction])}
    {const brief = $derived(narrow(table.direction))}
    <section class="flex min-w-0 flex-col gap-2" bind:clientWidth={widths[table.direction]}>
      <div class="flex min-h-control-sm items-center gap-2">
        <h3 class="flex items-center gap-1.5 text-sm font-medium">
          <table.Icon class="size-4" />{table.title}
          {#if loading}<Spinner class="size-3.5" />{/if}
        </h3>
        {#if brief}
          <Segmented
            options={SORTS}
            bind:value={() => sortBy, (by) => (picked = { range, by })}
            label={`Sort ${table.noun} by`}
            class="ml-auto" />
        {/if}
      </div>
      <div class="overflow-x-auto text-sm tabular-nums" role="table" aria-label={table.title}>
        <GridHeader {grid} class="h-8 border-b text-fg-muted" />
        <div role="rowgroup">
          {#each grid.rows as entry, i (entry.username)}
            <div
              role="row"
              class="grid min-h-8 items-center border-b last:border-b-0"
              style={grid.row}>
              <span role="cell" class="px-2 text-right text-fg-muted">{i + 1}</span>
              <span role="cell" class="min-w-0 px-2">
                <Username name={entry.username} />
                {#if brief}
                  <span class="block truncate text-xs text-fg-muted">
                    {plural(entry.count, "file", "files")} · {formatBytes(entry.totalBytes)}
                  </span>
                {/if}
              </span>
              {#if !brief}
                <span role="cell" class="truncate px-2 text-right">{formatCount(entry.count)}</span>
                <span role="cell" class="truncate px-2 text-right">
                  {formatBytes(entry.totalBytes)}
                </span>
                {#if !viewport.phone}
                  <span role="cell" class="truncate px-2 text-right">
                    {formatSpeed(entry.averageSpeed)}
                  </span>
                {/if}
              {/if}
              {#if !viewport.phone}
                <span role="cell" class="flex justify-end px-1">
                  {#each reach(entry.username, { only: ["shares"] }) as action (action.id)}
                    <Tooltip text={action.of(entry.username)}>
                      {#snippet child({ props })}
                        <Button
                          {...props}
                          variant="ghost"
                          size="icon-sm"
                          href={action.href}
                          aria-label={action.of(entry.username)}>
                          <action.icon />
                        </Button>
                      {/snippet}
                    </Tooltip>
                  {/each}
                </span>
              {/if}
            </div>
          {:else}
            {#if rows}
              <EmptyRow text={`No ${table.noun} in this range`} />
            {/if}
          {/each}
        </div>
      </div>
    </section>
  {/each}
</div>
