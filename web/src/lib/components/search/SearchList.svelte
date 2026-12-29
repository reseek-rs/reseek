<script lang="ts" module>
  import { gridView } from "#lib/lists/table.svelte.js";

  /** the searches' sort and column widths, kept in this browser. Newest first with no sort */
  const view = gridView("reseek.searches", ["search", "files", "locked", "users", "ended"], null);
</script>

<script lang="ts">
  import { goto } from "$app/navigation";
  import BrushCleaningIcon from "@lucide/svelte/icons/brush-cleaning";
  import CircleStopIcon from "@lucide/svelte/icons/circle-stop";
  import LockIcon from "@lucide/svelte/icons/lock";
  import RefreshCwIcon from "@lucide/svelte/icons/refresh-cw";
  import SearchIcon from "@lucide/svelte/icons/search";
  import Trash2Icon from "@lucide/svelte/icons/trash-2";
  import { SvelteSet } from "svelte/reactivity";

  import { app } from "#lib/app.svelte.js";
  import ErrorSegment from "#lib/components/ErrorSegment.svelte";
  import Badge from "#lib/components/ui/Badge.svelte";
  import Button from "#lib/components/ui/Button.svelte";
  import Card from "#lib/components/ui/Card.svelte";
  import Checkbox from "#lib/components/ui/Checkbox.svelte";
  import EmptyState from "#lib/components/ui/EmptyState.svelte";
  import GridHeader from "#lib/components/ui/GridHeader.svelte";
  import Skeleton from "#lib/components/ui/Skeleton.svelte";
  import Spinner from "#lib/components/ui/Spinner.svelte";
  import Time from "#lib/components/ui/Time.svelte";
  import Tooltip from "#lib/components/ui/Tooltip.svelte";
  import { toast } from "#lib/feedback/toast.svelte.js";
  import { columnWidth, formatCount, NONE, plural, WIDEST } from "#lib/format.js";
  import { freezesWhileUsed } from "#lib/lists/interaction.svelte.js";
  import { ListControl } from "#lib/lists/list.svelte.js";
  import { Grid, type GridColumn, keptIn } from "#lib/lists/table.svelte.js";
  import { ListWindow } from "#lib/lists/virtual.svelte.js";
  import { keepCurrent } from "#lib/live/keep.svelte.js";
  import { href } from "#lib/nav.js";
  import {
    isDone,
    openSearch,
    scopeLabel,
    type Search,
    searches
  } from "#lib/search/searches.svelte.js";
  import { session } from "#lib/session.svelte.js";
  import { settings } from "#lib/settings.svelte.js";
  import { SEARCHES } from "#lib/ui/bindings.js";
  import { footBars } from "#lib/ui/footbars.svelte.js";
  import { isPressed } from "#lib/ui/keys.js";
  import { rem, viewport } from "#lib/ui/viewport.svelte.js";

  import StatusIcon from "./StatusIcon.svelte";

  keepCurrent(
    () => void searches.load(),
    () => "search",
    searches.list.freeze
  );
  // a stream reopened for this topic resumes where it was and sends no list, so the page asks
  void searches.load();

  const working = new SvelteSet<string>();

  const canWrite = $derived(session.can("readWrite"));
  // newest first; a search's start never changes, so a row never moves once it is placed
  const newest = $derived(
    searches.list.rows
      .filter((s) => !searches.hidden.has(s.id))
      .toSorted((a, b) => Date.parse(b.startedAt) - Date.parse(a.startedAt))
  );
  const completed = $derived(newest.filter((s) => isDone(s.state)));

  /** the figures' columns, which a phone has no room for: the search's cell names its files */
  const FIGURES = new Set(["files", "locked", "users", "ended"]);
  const COLUMNS: GridColumn<Search>[] = [
    { id: "select", label: "Select", width: "2.5rem", quiet: true, fixed: true },
    { id: "state", label: "State", width: "2.5rem", quiet: true, fixed: true },
    {
      id: "search",
      label: "Search",
      width: "12rem",
      grow: true,
      value: (s) => s.searchText.toLowerCase()
    },
    {
      id: "files",
      label: "Files",
      width: columnWidth(WIDEST.count),
      end: true,
      descFirst: true,
      value: (s) => s.fileCount
    },
    {
      id: "locked",
      label: "Locked",
      width: columnWidth(WIDEST.count),
      end: true,
      descFirst: true,
      value: (s) => s.lockedFileCount
    },
    {
      id: "users",
      label: "Users",
      width: columnWidth(WIDEST.count),
      end: true,
      descFirst: true,
      value: (s) => s.responseCount
    },
    {
      id: "ended",
      label: "Ended",
      width: "7rem",
      descFirst: true,
      // a search still running ends after every other
      value: (s) => (s.endedAt ? Date.parse(s.endedAt) : Number.MAX_SAFE_INTEGER)
    },
    { id: "actions", label: "Actions", width: "5rem", quiet: true, fixed: true }
  ];
  const grid = new Grid<Search>({
    columns: () => COLUMNS,
    data: () => newest,
    ...keptIn(view),
    shown: () => COLUMNS.flatMap((c) => (viewport.phone && FIGURES.has(c.id) ? [] : [c.id]))
  });
  const rows = $derived(grid.rows);

  let headerHeight = $state(0);
  const list = new ListControl<Search>({
    lines: () => rows,
    key: (s) => s.id,
    id: (s) => s.id,
    onopen: (s) => void goto(href(`/searches/${s.id}`)),
    typeahead: (s) => s.searchText,
    onkey: (e, s) => removeOnKey(e, s),
    rendered: (index) => lines.isDrawn(index),
    reveal: (index) => lines.scrollTo(index)
  });
  // searches pile up until deleted; the window draws those in view
  const lines: ListWindow<Search> = new ListWindow(
    () => rows,
    (s) => s.id,
    () => ({
      estimateSize: () => 2.5 * rem.px,
      overscan: 10,
      place: "searches",
      scrollMargin: headerHeight,
      scrollPaddingStart: headerHeight,
      sizes: `${rem.px} ${settings.density} ${viewport.phone}`,
      onchange: () => list.scrolled()
    })
  );

  /** the selected searches still listed */
  const picked = $derived(newest.filter((s) => list.selected.has(s.id)));
  const pickedDone = $derived(picked.filter((s) => isDone(s.state)));
  const pickedRunning = $derived(picked.filter((s) => !isDone(s.state)));

  const stop = async (id: string) => {
    if (working.has(id)) return;
    working.add(id);
    const outcome = await searches.stop(id);
    working.delete(id);
    if (!outcome.ok) toast(outcome.error, "error");
  };
  const remove = (ids: string[]) => {
    // an Undo brings the rows back unselected, so a second Delete never takes them along
    for (const id of ids) list.selected.delete(id);
    searches.removeLater(ids);
  };
  /**
   * Delete removes the selection when the focused row is in it, else the focused row alone.
   * A search still running stays, as it does for the Delete button
   */
  const removeOnKey = (e: KeyboardEvent, focused: Search) => {
    if (!isPressed(SEARCHES.remove, e) || !canWrite) return false;
    const chosen = list.selected.has(focused.id) ? picked : [focused];
    const done = chosen.filter((s) => isDone(s.state));
    if (!done.length) return false;
    remove(done.map((s) => s.id));
    return true;
  };
</script>

{#if !searches.loaded && searches.error}
  <ErrorSegment caption={searches.error} retry={() => void searches.load()} retryLabel="Retry" />
{:else if !searches.loaded}
  <div class="flex flex-col gap-2 rounded-card border bg-surface p-4" aria-hidden="true">
    {#each [0, 1, 2, 3] as n (n)}<Skeleton class="h-6" />{/each}
  </div>
{:else if rows.length === 0}
  <EmptyState icon={SearchIcon} title="No searches yet" />
{:else}
  <Card title="Searches">
    {#snippet action()}
      <div class="flex flex-wrap items-center gap-inline">
        <span class="text-sm text-fg-muted tabular-nums">
          {plural(rows.length, "search", "searches")}
        </span>
        {#if canWrite}
          <Button
            icon="start"
            variant="outline"
            size="sm"
            disabled={!completed.length}
            onclick={() => remove(completed.map((c) => c.id))}>
            <BrushCleaningIcon />Clear completed
          </Button>
        {/if}
      </div>
    {/snippet}
    {#snippet flush()}
      <div
        class="max-h-[max(20rem,calc(var(--content-h)-16rem))] overflow-auto text-sm outline-none focus-visible:ring-2 focus-visible:ring-accent focus-visible:ring-inset"
        role="grid"
        aria-label="Searches"
        aria-multiselectable="true"
        aria-activedescendant={list.activeId}
        aria-rowcount={rows.length + 1}
        tabindex="0"
        {@attach lines.attach}
        {@attach list.attach}>
        <div class="sticky top-0 z-10" bind:offsetHeight={headerHeight}>
          <GridHeader
            {grid}
            all={list.allTick}
            rowindex={1}
            class="h-9 border-b bg-surface-muted text-fg-muted" />
        </div>
        <div
          role="rowgroup"
          class="relative"
          style:height={`${lines.total}px`}
          {@attach freezesWhileUsed(searches.list.freeze)}>
          {#each lines.drawn as { line: search, index, start } (search.id)}
            {const done = $derived(isDone(search.state))}
            {const scope = $derived(scopeLabel(search.scope))}
            <div
              role="row"
              {...list.line(search, index)}
              aria-rowindex={index + 2}
              data-index={index}
              data-id={search.id}
              {@attach lines.measure}
              class={[
                "group absolute inset-x-0 top-0 grid items-center list-row row-pad",
                working.has(search.id) && "cursor-wait opacity-60"
              ]}
              style={grid.row}
              style:transform={`translateY(${start - headerHeight}px)`}>
              <span role="gridcell" class="flex px-2">
                <Checkbox
                  aria-label={`Select ${search.searchText}`}
                  checked={list.selected.has(search.id)}
                  ontick={(range) => list.tick(search.id, range)} />
              </span>
              <span role="gridcell" class="flex px-2"><StatusIcon state={search.state} /></span>
              <span role="gridcell" class="min-w-0 px-2">
                <a
                  href={href(`/searches/${search.id}`)}
                  dir="auto"
                  class="font-medium wrap-anywhere hover:underline">
                  {search.searchText}
                </a>
                {#if scope}
                  <Tooltip text={scope} clipped>
                    {#snippet child({ props })}
                      <Badge {...props} tone="accent" class="ml-1">{scope}</Badge>
                    {/snippet}
                  </Tooltip>
                {/if}
                {#if viewport.phone}
                  <span class="block text-xs text-fg-muted">
                    {plural(search.fileCount, "file", "files")}{#if search.endedAt}
                      {" · "}<Time at={search.endedAt} />
                    {/if}
                  </span>
                {/if}
              </span>
              {#if !viewport.phone}
                <span role="gridcell" class="truncate px-2 text-right tabular-nums">
                  {formatCount(search.fileCount)}
                </span>
                <span role="gridcell" class="truncate px-2 text-right text-fg-muted tabular-nums">
                  <LockIcon class="inline size-3 text-warning-icon" />
                  {formatCount(search.lockedFileCount)}
                </span>
                <span role="gridcell" class="truncate px-2 text-right tabular-nums">
                  {formatCount(search.responseCount)}
                </span>
                <span role="gridcell" class="truncate px-2 text-fg-muted tabular-nums">
                  {#if search.endedAt}<Time at={search.endedAt} />{:else}{NONE}{/if}
                </span>
              {/if}
              <span role="gridcell" class="flex justify-end px-1">
                {#if working.has(search.id)}
                  <Spinner class="size-4" />
                {:else if canWrite}
                  <span class="inline-flex row-action">
                    <Tooltip text="Search again">
                      {#snippet child({ props })}
                        <Button
                          {...props}
                          variant="ghost"
                          size="icon-sm"
                          aria-label="Search again"
                          disabled={!app.isServerConnected}
                          onclick={() => openSearch(search.searchText, search.scope)}>
                          <RefreshCwIcon />
                        </Button>
                      {/snippet}
                    </Tooltip>
                    <Tooltip text={done ? "Delete" : "Stop"}>
                      {#snippet child({ props })}
                        <Button
                          {...props}
                          variant="ghost"
                          size="icon-sm"
                          class="text-danger"
                          aria-label={done ? "Delete" : "Stop"}
                          onclick={() => (done ? remove([search.id]) : void stop(search.id))}>
                          {#if done}<Trash2Icon />{:else}<CircleStopIcon />{/if}
                        </Button>
                      {/snippet}
                    </Tooltip>
                  </span>
                {/if}
              </span>
            </div>
          {/each}
        </div>
      </div>
    {/snippet}
  </Card>
{/if}

{#if picked.length}
  <div
    class="selection-bar"
    role="toolbar"
    aria-label="Selected searches"
    {@attach footBars.attach}>
    <span class="text-sm">{formatCount(picked.length)} selected</span>
    {#if canWrite && pickedRunning.length}
      <Button
        size="sm"
        variant="outline"
        onclick={() => {
          for (const s of pickedRunning) void stop(s.id);
        }}>
        Stop
      </Button>
    {/if}
    {#if canWrite && pickedDone.length}
      <Button size="sm" variant="outline" onclick={() => remove(pickedDone.map((s) => s.id))}>
        Delete
      </Button>
    {/if}
    <Button size="sm" variant="ghost" onclick={() => list.clear()}>Clear</Button>
  </div>
{/if}
