<script lang="ts" module>
  import { gridView } from "#lib/lists/table.svelte.js";

  /** the event log's column widths, kept in this browser; the daemon orders it, newest first */
  const view = gridView("reseek.system.events", [], null);
</script>

<script lang="ts">
  import CalendarCheckIcon from "@lucide/svelte/icons/calendar-check";
  import InfoIcon from "@lucide/svelte/icons/info";
  import Maximize2Icon from "@lucide/svelte/icons/maximize-2";

  import { api, type Schemas } from "#lib/api/client.js";
  import ErrorSegment from "#lib/components/ErrorSegment.svelte";
  import Button from "#lib/components/ui/Button.svelte";
  import Code from "#lib/components/ui/Code.svelte";
  import Dialog from "#lib/components/ui/Dialog.svelte";
  import EmptyState from "#lib/components/ui/EmptyState.svelte";
  import * as Filter from "#lib/components/ui/filter/filter.js";
  import GridHeader from "#lib/components/ui/GridHeader.svelte";
  import PageFooter from "#lib/components/ui/PageFooter.svelte";
  import Skeleton from "#lib/components/ui/Skeleton.svelte";
  import Time from "#lib/components/ui/Time.svelte";
  import Tooltip from "#lib/components/ui/Tooltip.svelte";
  import Username from "#lib/components/users/Username.svelte";
  import { ListAddress, listField } from "#lib/lists/address.svelte.js";
  import type { ActiveFilter } from "#lib/lists/filtered.js";
  import { freezesWhileUsed } from "#lib/lists/interaction.svelte.js";
  import { ListControl } from "#lib/lists/list.svelte.js";
  import { Paged } from "#lib/lists/paged.svelte.js";
  import { Grid, keptIn } from "#lib/lists/table.svelte.js";
  import { live } from "#lib/live/live.svelte.js";
  import { call } from "#lib/request.js";
  import { EVENT_TYPES, eventSummary, payloadText, RAISED_SETTLE_MS } from "#lib/system/events.js";
  import { kept } from "#lib/ui/kept.svelte.js";
  import { viewport } from "#lib/ui/viewport.svelte.js";

  // the event log, newest first, a page at a time, with its type filter and page in the address
  type Props = {
    /** the address, which holds the types and the page shown */
    query: URLSearchParams;
    /** puts another address in its place */
    onquery: (query: URLSearchParams) => void;
  };
  let { query, onquery }: Props = $props();

  type Record = Schemas["EventRecord"];

  const address = new ListAddress(
    { types: listField("type", EVENT_TYPES) },
    () => query,
    (next) => onquery(next)
  );
  const types = $derived(address.at.types);

  let shown = $state<Record | null>(null);
  const payload = kept(() => shown);

  const paged = new Paged<Record, { type?: string }>({
    key: (e) => e.id,
    query: () => ({ type: types.length ? types.join(",") : undefined }),
    place: () => address.at,
    onplace: (place) => address.set(place),
    read: (filter, at) =>
      call(() => api.GET("/api/v0/events", { params: { query: { ...filter, ...at } } })),
    topic: () => "events"
  });
  // the first page follows new events as they are raised, read once for a burst of them and once
  // the list is no longer held
  $effect(() => {
    let timer: ReturnType<typeof setTimeout> | undefined;
    const stop = live.on("events.raised", () => {
      if (paged.page !== 1 || timer !== undefined) return;
      timer = setTimeout(() => {
        timer = undefined;
        paged.reload();
      }, RAISED_SETTLE_MS);
    });
    return () => {
      stop();
      clearTimeout(timer);
    };
  });

  const events = $derived(paged.items);
  const grid = new Grid<Record>({
    columns: () => [
      { id: "id", label: "Id", width: "2.5rem", quiet: true, fixed: true },
      { id: "timestamp", label: "Timestamp", width: "11rem" },
      { id: "type", label: "Type", width: "13.5rem" },
      { id: "data", label: "Data", width: "16rem", grow: true }
    ],
    data: () => events,
    ...keptIn(view),
    // a phone puts the type and the time above the data, in its one column
    shown: () => (viewport.phone ? ["data"] : ["id", "timestamp", "type", "data"])
  });
  const list = new ListControl<Record>({
    lines: () => events,
    key: (e) => e.id,
    id: (e) => e.id,
    onopen: (e) => (shown = e)
  });

  const EVENTS = ["event", "events"] as const;
  const TYPE_OPTIONS = EVENT_TYPES.map((type) => ({ value: type, label: type }));
  let toolbar = $state<HTMLElement | null>(null);
  /** the list reloads as the types change, so focus goes to the types menu, which stays */
  const refocus = () => toolbar?.querySelector("button")?.focus();
  const filters = $derived<ActiveFilter[]>(
    types.map((type) => ({
      id: type,
      label: type,
      clear: () => address.filter({ types: address.at.types.filter((t) => t !== type) })
    }))
  );
</script>

<Filter.Bar bind:ref={toolbar} {filters} total={paged.loaded ? paged.total : null} noun={EVENTS}>
  <Filter.Panel {filters}>
    <Filter.Menu
      label="Type"
      options={TYPE_OPTIONS}
      chosen={types}
      onchosen={(chosen) => address.filter({ types: chosen })} />
  </Filter.Panel>
</Filter.Bar>

{#if paged.loaded}
  <Filter.Summary {filters} shown={paged.total} total={null} noun={EVENTS} {refocus} />
{/if}

{#if paged.error && !events.length}
  <ErrorSegment caption={paged.error} retry={() => void paged.load()} retryLabel="Retry" />
{:else if !paged.loaded}
  <Skeleton class="h-64" />
{:else if !events.length && types.length}
  <Filter.Empty {filters} total={null} noun={EVENTS} {refocus} />
{:else if !events.length}
  <EmptyState icon={CalendarCheckIcon} title="No events" />
{:else}
  <div
    class="overflow-clip rounded-card border bg-surface text-sm outline-none focus-visible:ring-2 focus-visible:ring-accent"
    role="grid"
    aria-label="Events"
    aria-multiselectable="true"
    aria-activedescendant={list.activeId}
    tabindex="0"
    {@attach list.attach}
    {@attach freezesWhileUsed(paged.rows.freeze)}>
    <GridHeader pinned {grid} class="h-9 border-b bg-surface-muted text-fg-muted" />
    <div role="rowgroup" class="overflow-x-auto">
      {#each events as e, i (e.id)}
        {const summary = $derived(eventSummary(e))}
        <div
          role="row"
          {...list.line(e, i)}
          class="grid items-center list-row row-pad font-mono text-xs"
          style={grid.row}>
          {#if !viewport.phone}
            <span role="gridcell" class="flex px-2">
              <Tooltip text={e.id} dense>
                {#snippet child({ props })}
                  <InfoIcon {...props} class="size-4 text-fg-muted" aria-label={e.id} />
                {/snippet}
              </Tooltip>
            </span>
            <span role="gridcell" class="truncate px-2">
              <Time at={e.timestamp} as="dateTime" />
            </span>
            <Tooltip text={e.type} clipped>
              {#snippet child({ props })}
                <span {...props} role="gridcell" class="truncate px-2">{e.type}</span>
              {/snippet}
            </Tooltip>
          {/if}
          <span role="gridcell" class="flex min-w-0 items-center gap-2 pr-1 pl-2">
            <span class="flex min-w-0 flex-1 flex-col">
              {#if viewport.phone}
                <span class="flex min-w-0 gap-2">
                  <span class="truncate">{e.type}</span>
                  <span class="ml-auto shrink-0 text-fg-muted">
                    <Time at={e.timestamp} as="dateTime" />
                  </span>
                </span>
              {/if}
              <span class="flex min-w-0 items-center gap-2">
                {#if summary.user}
                  <span class="flex max-w-1/2 min-w-0 shrink-0 font-sans">
                    <Username name={summary.user} />
                  </span>
                {/if}
                <Tooltip text={summary.text} clipped>
                  {#snippet child({ props })}
                    <span
                      {...props}
                      class="min-w-0 flex-1 truncate font-sans text-fg-muted"
                      dir="auto">
                      {summary.text}
                    </span>
                  {/snippet}
                </Tooltip>
              </span>
            </span>
            <Tooltip text="Show full payload">
              {#snippet child({ props })}
                <Button
                  {...props}
                  variant="ghost"
                  size="icon-sm"
                  class="shrink-0"
                  aria-label="Show full payload"
                  onclick={() => (shown = e)}>
                  <Maximize2Icon />
                </Button>
              {/snippet}
            </Tooltip>
          </span>
        </div>
      {/each}
    </div>
  </div>
  <PageFooter
    place={{ page: paged.page, size: paged.size }}
    total={paged.total}
    noun={EVENTS}
    onplace={(place) => paged.go(place)} />
{/if}

<Dialog
  bind:open={() => shown !== null, (o) => !o && (shown = null)}
  title={payload.current?.type ?? ""}
  description={
    payload.current ? `${payload.current.id} at ${payload.current.timestamp}` : undefined
  }
  class="w-[min(40rem,calc(100vw-2rem))]">
  <Code
    class="max-h-[60svh] text-xs"
    language="json"
    aria-label="Payload"
    value={payload.current ? payloadText(payload.current.data) : ""}
    readonly />
</Dialog>
