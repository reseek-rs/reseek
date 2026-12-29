<script lang="ts" module>
  import { choiceField } from "#lib/lists/address.svelte.js";
  import { gridView } from "#lib/lists/table.svelte.js";

  /** the columns the daemon sorts a user's transfers by, and what it calls each sort */
  const SORTS = {
    file: "filename",
    size: "size",
    progress: "progress",
    requested: "requestedAt"
  } as const;

  /**
   * the sort and column widths of a user's transfers, kept in this browser; unsorted, they are
   * newest first
   */
  const view = gridView("reseek.users.transfers", Object.keys(SORTS), null);

  /** one direction, in the address as `direction`; both without it */
  const FIELDS = { direction: choiceField("direction", ["download", "upload"]) };
</script>

<script lang="ts">
  import ArrowDownIcon from "@lucide/svelte/icons/arrow-down";
  import ArrowUpIcon from "@lucide/svelte/icons/arrow-up";
  import RepeatIcon from "@lucide/svelte/icons/repeat";

  import { api, byUser } from "#lib/api/client.js";
  import LoadError from "#lib/components/LoadError.svelte";
  import TransferRow from "#lib/components/transfers/TransferRow.svelte";
  import ConfirmDialog from "#lib/components/ui/ConfirmDialog.svelte";
  import EmptyState from "#lib/components/ui/EmptyState.svelte";
  import * as Filter from "#lib/components/ui/filter/filter.js";
  import GridHeader from "#lib/components/ui/GridHeader.svelte";
  import PageFooter from "#lib/components/ui/PageFooter.svelte";
  import Segmented from "#lib/components/ui/Segmented.svelte";
  import Skeleton from "#lib/components/ui/Skeleton.svelte";
  import Tooltip from "#lib/components/ui/Tooltip.svelte";
  import { getFileName } from "#lib/format.js";
  import { ListAddress } from "#lib/lists/address.svelte.js";
  import { freezesWhileUsed } from "#lib/lists/interaction.svelte.js";
  import { ListControl } from "#lib/lists/list.svelte.js";
  import { Paged } from "#lib/lists/paged.svelte.js";
  import type { Place } from "#lib/lists/pages.js";
  import { Grid, type GridColumn, keptIn } from "#lib/lists/table.svelte.js";
  import { live } from "#lib/live/live.svelte.js";
  import { call } from "#lib/request.js";
  import { content } from "#lib/shell/content.svelte.js";
  import { act, storeOf } from "#lib/transfers/actions.js";
  import { type ColumnId, COLUMNS, PHONE_COLUMNS } from "#lib/transfers/grid/columns.js";
  import { onScreen } from "#lib/transfers/grid/grid.svelte.js";
  import { isActive, isCancelable, type Transfer } from "#lib/transfers/states.js";
  import { uploads } from "#lib/transfers/transfers.svelte.js";
  import { viewport } from "#lib/ui/viewport.svelte.js";
  import { blocking } from "#lib/users/block.svelte.js";

  // the transfers with one user, both directions or one, a page at a time in the sort the header
  // sets, live. The direction and the page are in the address
  type Props = {
    username: string;
    /** the address, which holds the direction and the page shown */
    query: URLSearchParams;
    /** puts another address in its place */
    onquery: (query: URLSearchParams) => void;
  };

  let { username, query, onquery }: Props = $props();

  const address = new ListAddress(
    FIELDS,
    () => query,
    (next) => onquery(next)
  );
  const direction = $derived(address.at.direction);
  let removing = $state<Transfer | null>(null);
  let confirmOpen = $state(false);

  const paged = new Paged({
    key: (t: Transfer) => t.id,
    query: () => {
      const sort = view.sort && SORTS[view.sort.id as keyof typeof SORTS];
      return {
        direction:
          direction === "download"
            ? ("Download" as const)
            : direction === "upload"
              ? ("Upload" as const)
              : undefined,
        ...(sort && view.sort ? { sort, order: view.sort.dir } : {})
      };
    },
    place: () => address.at,
    onplace: (place) => address.set(place),
    read: (filter, at) =>
      call(() =>
        api.GET("/api/v0/users/{username}/transfers", {
          params: {
            path: byUser(username).path,
            query: { ...byUser(username).query, ...filter, ...at }
          }
        })
      ),
    topic: () => "transfers"
  });
  const rows = paged.rows;
  /** Shows another page from its top */
  const goPlace = (next: Place) => {
    paged.go(next);
    content.scroller?.scrollTo({ top: 0 });
  };
  // this user's transfers change in place; a new one shows with the next load. The list holds
  // removed transfers too, so a removed one stays, marked removed
  $effect(() =>
    live.on("transfers.updated", (t) => {
      if (rows.get(t.id)) rows.upsert(t);
    })
  );
  $effect(() => live.on("transfers.removed", (t) => rows.assign(t.id, { removed: true })));
  $effect(() =>
    live.on("transfers.added", (t) => {
      if (t.username === username) void paged.load();
    })
  );

  /** the transfers screen's cells for the file, its size, its state and when it was asked for */
  const CELLS: ColumnId[] = ["file", "size", "progress", "requested", "actions"];
  const grid = new Grid<Transfer>({
    columns: (): GridColumn<Transfer>[] => [
      { id: "direction", label: "Direction", width: "2rem", quiet: true, fixed: true },
      // the daemon sorts, so a column sorts only where it can
      ...COLUMNS.filter((c) => CELLS.includes(c.id)).map((c) => ({
        ...onScreen(c),
        value: undefined,
        sortable: c.id in SORTS
      }))
    ],
    data: () => paged.items,
    ...keptIn(view),
    setSort: (next) => {
      view.sort = next;
      if (paged.page !== 1) paged.go({ page: 1, size: paged.size });
    },
    shown: () => ["direction", ...CELLS.filter((id) => !viewport.phone || id in PHONE_COLUMNS)],
    presorted: true
  });
  const shown = $derived(grid.rows);
  /** the cells the transfer's own row draws, after its direction */
  const columns = $derived(
    grid.columns.flatMap((c) => (c.id === "direction" ? [] : [c.id as ColumnId]))
  );
  const list = new ListControl<Transfer>({
    lines: () => shown,
    key: (t) => t.id,
    id: (t) => t.id,
    typeahead: (t) => getFileName(t.filename)
  });
  const noun = $derived(
    direction === "download"
      ? (["download", "downloads"] as const)
      : direction === "upload"
        ? (["upload", "uploads"] as const)
        : (["transfer", "transfers"] as const)
  );

  const directionOf = (t: Transfer) => (t.direction === "Upload" ? "upload" : "download");
  const remove = (t: Transfer) => {
    if (!isActive(t.state)) return void act(storeOf(t), "remove", [t.id]);
    removing = t;
    confirmOpen = true;
  };

  /** Cancels the user's unfinished uploads listed here, then asks to block them */
  const denyAndBlock = async () => {
    const ids = shown
      .filter((t) => t.direction === "Upload" && isCancelable(t.state))
      .map((t) => t.id);
    await act(uploads, "cancel", ids);
    blocking.ask(username, ["uploads"]);
  };
</script>

<Filter.Bar filters={[]} total={paged.loaded ? paged.total : null} {noun}>
  <!-- which transfers the list is, rather than a filter on it -->
  <Segmented
    options={[
      { id: "both", label: "Both" },
      { id: "download", label: "Downloads" },
      { id: "upload", label: "Uploads" }
    ]}
    bind:value={
      () => direction || "both",
      (next) => address.filter({ direction: FIELDS.direction.read(next) })
    }
    label="Direction"
    size="sm" />
</Filter.Bar>

<LoadError loader={paged} />

{#if !paged.loaded}
  <Skeleton class="h-40" />
{:else if !shown.length}
  <EmptyState icon={RepeatIcon} title={`No ${noun[1]} with this user`} />
{:else}
  <div
    class="overflow-clip rounded-card border bg-surface text-sm tabular-nums outline-none focus-visible:ring-2 focus-visible:ring-accent"
    role="grid"
    aria-label={`Transfers with ${username}`}
    aria-multiselectable="true"
    aria-rowcount={paged.total + 1}
    aria-activedescendant={list.activeId}
    tabindex="0"
    {@attach list.attach}>
    <GridHeader pinned {grid} rowindex={1} class="h-9 border-b bg-surface-muted text-fg-muted" />
    <div role="rowgroup" class="overflow-x-auto" {@attach freezesWhileUsed(rows.freeze)}>
      {#each shown as t, i (t.id)}
        <div
          role="row"
          {...list.line(t, i)}
          aria-rowindex={(paged.page - 1) * paged.size + i + 2}
          class={[
            "group relative isolate grid items-center list-row row-pad",
            (t.removed || rows.removed.has(t.id)) && "opacity-40"
          ]}
          style={grid.row}>
          <span role="gridcell" class="flex px-2">
            {#if t.removed || rows.removed.has(t.id)}<span class="sr-only">Removed</span>{/if}
            <Tooltip text={t.direction} dense spoken>
              {#snippet child({ props })}
                <span {...props} class="inline-flex">
                  {#if t.direction === "Upload"}
                    <ArrowUpIcon class="size-4 text-upload" />
                  {:else}
                    <ArrowDownIcon class="size-4 text-download" />
                  {/if}
                </span>
              {/snippet}
            </Tooltip>
          </span>
          <TransferRow
            transfer={t}
            direction={directionOf(t)}
            {columns}
            depth={0}
            showFolder
            selected={list.selected.has(t.id)}
            speeds={[]}
            onselect={(range) => list.tick(t.id, range)}
            onremove={() => remove(t)}
            onblock={(deny) => (deny ? void denyAndBlock() : blocking.ask(username))} />
        </div>
      {/each}
    </div>
  </div>
  <PageFooter
    place={{ page: paged.page, size: paged.size }}
    total={paged.total}
    {noun}
    onplace={goPlace} />
{/if}

<ConfirmDialog
  bind:open={confirmOpen}
  title="Remove a running transfer?"
  body="The transfer is canceled first. The file on disk is kept."
  confirm="Remove"
  danger
  onconfirm={() => removing && void act(storeOf(removing), "remove", [removing.id])} />
