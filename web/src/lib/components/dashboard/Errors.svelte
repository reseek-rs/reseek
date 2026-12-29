<script lang="ts">
  import { untrack } from "svelte";

  import type { Schemas } from "#lib/api/client.js";
  import Button from "#lib/components/ui/Button.svelte";
  import Dialog from "#lib/components/ui/Dialog.svelte";
  import EmptyRow from "#lib/components/ui/EmptyRow.svelte";
  import MiddleTruncate from "#lib/components/ui/MiddleTruncate.svelte";
  import Segmented from "#lib/components/ui/Segmented.svelte";
  import Time from "#lib/components/ui/Time.svelte";
  import Tooltip from "#lib/components/ui/Tooltip.svelte";
  import Username from "#lib/components/users/Username.svelte";
  import { merged, type Point, reports, TOP, type Window } from "#lib/dashboard/reports.js";
  import { ERRORS } from "#lib/dashboard/series.js";
  import {
    columnWidth,
    dateTime,
    formatBytes,
    formatCount,
    formatDate,
    formatSpeed,
    getFileName,
    truncate
  } from "#lib/format.js";
  import {
    DIRECTION_NAME,
    type Direction,
    endingText,
    stateName,
    type TransferState
  } from "#lib/transfers/states.js";
  import { kept } from "#lib/ui/kept.svelte.js";

  import AreaChart from "./AreaChart.svelte";

  // failed transfers: over time, by error, and the latest ones
  let { span, data }: { span: Window; data: Point[] } = $props();

  type Which = Direction | "All";
  type Pareto = Schemas["ExceptionCount"] & { direction: Direction };
  type Recent = Schemas["TransferExceptionDetail"];

  let hidden = $state<Direction[]>([]);
  let paretoWhich = $state<Which>("All");
  let recentWhich = $state<Which>("All");
  let exception = $state<string | null>(null);
  /** both null until their first answer, when a table with no lines is not yet an empty one */
  let pareto = $state.raw<Pareto[] | null>(null);
  let recent = $state.raw<Recent[] | null>(null);
  let paretoError = $state("");
  let recentError = $state("");
  let detail = $state<Recent | null>(null);
  const opened = kept(() => detail);

  const directions = (which: Which): Direction[] =>
    which === "All" ? ["upload", "download"] : [which];

  let paretoAsk = 0;
  $effect(() => {
    const w = span;
    const which = paretoWhich;
    const at = ++paretoAsk;
    untrack(async () => {
      const answers = await Promise.all(directions(which).map((d) => reports.pareto(w, d)));
      if (at !== paretoAsk) return;
      const failed = answers.find((o) => !o.ok);
      if (failed && !failed.ok) return void (paretoError = failed.error);
      paretoError = "";
      const [first, second] = answers.map((o) => (o.ok ? o.data.items : []));
      pareto =
        which === "All"
          ? merged(first, second, (a, b) => b.count - a.count)
          : first.map((r) => ({ ...r, direction: which }));
    });
  });

  let recentAsk = 0;
  $effect(() => {
    const w = span;
    const which = recentWhich;
    const only = exception;
    const at = ++recentAsk;
    untrack(async () => {
      const answers = await Promise.all(
        directions(which).map((direction) => reports.exceptions(w, direction, only ?? undefined))
      );
      if (at !== recentAsk) return;
      const failed = answers.find((o) => !o.ok);
      if (failed && !failed.ok) return void (recentError = failed.error);
      recentError = "";
      recent = answers
        .flatMap((o) => (o.ok ? o.data.items : []))
        .toSorted((a, b) => Date.parse(b.endedAt) - Date.parse(a.endedAt))
        .slice(0, TOP);
    });
  });

  const top = $derived(pareto?.[0]?.count || 1);

  /** the direction toggles' words, the values being the API's directions */
  const WHICH: Record<Which, string> = { upload: "Uploads", download: "Downloads", All: "All" };
  /** how a failed transfer ended, as the start of its line: "Failed", "Timed out" */
  const endingWord = (state: TransferState) => {
    const word = endingText(state);
    return word.charAt(0).toUpperCase() + word.slice(1);
  };

  /** how much of an error message a table line shows */
  const CUT = 80;
  /** the widest time the recent errors write, one from another year */
  const TIME_WIDTH = columnWidth(dateTime("2000-12-28T12:49:00Z", 0));
</script>

{#snippet which(value: Which, set: (w: Which) => void, label: string)}
  <Segmented
    options={(["upload", "download", "All"] as const).map((w) => ({ id: w, label: WHICH[w] }))}
    bind:value={() => value, set}
    {label}
    size="sm" />
{/snippet}

<AreaChart {data} view={ERRORS} bind:hidden label="Errors over time" />

<section class="flex flex-col gap-2">
  <div class="flex flex-wrap items-center gap-inline">
    <h3 class="text-sm font-medium">Top {TOP} errors by type</h3>
    {@render which(paretoWhich, (w) => (paretoWhich = w), "Direction of the error counts")}
  </div>
  {#if paretoError}
    <p class="text-sm text-danger">Could not load errors by type: {paretoError}</p>
  {/if}
  <!-- a phone scrolls the table sideways, so the messages keep their width -->
  <div class="overflow-x-auto">
    <table class="data-table dense w-full min-w-[36rem] text-sm">
      <thead>
        <tr>
          <th>Direction</th>
          <th>Error</th>
          <th class="w-24"></th>
          <th class="text-right">Count</th>
          <th class="text-right">Users</th>
        </tr>
      </thead>
      <tbody>
        {#each pareto ?? [] as row (`${row.direction}-${row.exception}`)}
          <tr class={[exception !== null && exception === row.exception && "bg-accent-soft/60"]}>
            <td>{DIRECTION_NAME[row.direction]}</td>
            <td class="whitespace-normal">
              <!-- the reports can ask for one message but not for none, so an error without a
                   message is no filter -->
              {#if typeof row.exception !== "string"}
                <span class="text-fg-muted">(no message)</span>
              {:else}
                {const message = $derived(row.exception)}
                <!-- the whole message where it is cut, which a click also shows in recent errors -->
                <Tooltip
                  text={message.length > CUT ? message : "Show only this error in recent errors"}>
                  {#snippet child({ props })}
                    <button
                      {...props}
                      type="button"
                      class="text-left hover:underline"
                      onclick={() => (exception = exception === message ? null : message)}>
                      {truncate(message, CUT)}
                    </button>
                  {/snippet}
                </Tooltip>
              {/if}
            </td>
            <td>
              <div class="h-1.5 rounded-full bg-surface-muted">
                <div
                  class="h-full rounded-full bg-danger/60"
                  style:width={`${Math.round((row.count / top) * 100)}%`}></div>
              </div>
            </td>
            <td class="text-right font-medium tabular-nums">{formatCount(row.count)}</td>
            <td class="text-right tabular-nums">{formatCount(row.distinctUsers)}</td>
          </tr>
        {:else}
          {#if pareto}<EmptyRow colspan={5} text="No errors in this range" />{/if}
        {/each}
      </tbody>
    </table>
  </div>
</section>

<section class="flex flex-col gap-2">
  <div class="flex flex-wrap items-center gap-inline">
    <h3 class="text-sm font-medium">Latest {TOP} errors</h3>
    {@render which(recentWhich, (w) => (recentWhich = w), "Direction of the recent errors")}
    {#if exception}
      <Button size="sm" variant="ghost" onclick={() => (exception = null)}>Show all errors</Button>
    {/if}
  </div>
  {#if recentError}
    <p class="text-sm text-danger">Could not load recent errors: {recentError}</p>
  {/if}
  <div class="overflow-x-auto">
    <!-- the user and the file take set shares and cut their text, the error has the rest and
         wraps, which on a phone is room for a few words; the widths are set here, where the
         font is the cells' -->
    <table class="data-table dense w-full min-w-[50rem] table-fixed text-sm">
      <colgroup>
        <col style:width={TIME_WIDTH} />
        <col style:width={columnWidth("Download")} />
        <col class="w-1/6" />
        <col class="w-1/5" />
        <col />
      </colgroup>
      <thead>
        <tr>
          <th>Time</th>
          <th>Direction</th>
          <th>Username</th>
          <th>Filename</th>
          <th>Error</th>
        </tr>
      </thead>
      <tbody>
        {#each recent ?? [] as row (row.id)}
          <tr>
            <td><Time at={row.endedAt} as="dateTime" /></td>
            <td>{DIRECTION_NAME[row.direction]}</td>
            <td class="overflow-hidden"><Username name={row.username} /></td>
            <td>
              <Tooltip text={row.filename} dense>
                {#snippet child({ props })}
                  <button
                    {...props}
                    type="button"
                    class="flex max-w-full text-left hover:underline"
                    onclick={() => (detail = row)}>
                    <MiddleTruncate text={getFileName(row.filename)} />
                  </button>
                {/snippet}
              </Tooltip>
            </td>
            <td class="wrap-anywhere whitespace-normal">
              <span class="font-medium">{endingWord(row.state)}</span>
              {#if row.exception}
                <Tooltip text={row.exception.length > CUT ? row.exception : undefined} dense spoken>
                  {#snippet child({ props })}
                    <span {...props} class="text-fg-muted">{truncate(row.exception, CUT)}</span>
                  {/snippet}
                </Tooltip>
              {/if}
            </td>
          </tr>
        {:else}
          {#if recent}<EmptyRow colspan={5} text="No errors in this range" />{/if}
        {/each}
      </tbody>
    </table>
  </div>
</section>

<Dialog
  bind:open={() => detail !== null, (o) => !o && (detail = null)}
  title={opened.current ? getFileName(opened.current.filename) : ""}
  class="w-[min(40rem,calc(100vw-2rem))]">
  {#if opened.current}
    {const d = $derived(opened.current)}
    <dl class="grid grid-cols-[auto_1fr] gap-x-4 gap-y-1 text-sm">
      <dt class="text-fg-muted">User</dt>
      <dd><Username name={d.username} /></dd>
      <dt class="text-fg-muted">Direction</dt>
      <dd>{DIRECTION_NAME[d.direction]}</dd>
      <dt class="text-fg-muted">File</dt>
      <dd class="cursor-text font-mono text-xs wrap-anywhere">{d.filename}</dd>
      <dt class="text-fg-muted">Size</dt>
      <dd>{formatBytes(d.size)}, {formatBytes(d.bytesTransferred)} transferred</dd>
      <dt class="text-fg-muted">State</dt>
      <dd>{stateName(d.state)}</dd>
      <dt class="text-fg-muted">Requested</dt>
      <dd><Time at={d.requestedAt} as="full" /></dd>
      {#if d.enqueuedAt}
        <dt class="text-fg-muted">Queued</dt>
        <dd><Time at={d.enqueuedAt} as="full" /></dd>
      {/if}
      {#if d.startedAt}
        <dt class="text-fg-muted">Started</dt>
        <dd><Time at={d.startedAt} as="full" /></dd>
      {/if}
      <dt class="text-fg-muted">Ended</dt>
      <dd><Time at={d.endedAt} as="full" /></dd>
      <dt class="text-fg-muted">Speed</dt>
      <dd>{formatSpeed(d.averageSpeed)}</dd>
      {#if d.exception}
        <dt class="text-fg-muted">Error</dt>
        <dd class="cursor-text font-mono text-xs wrap-anywhere">{d.exception}</dd>
      {/if}
    </dl>
  {/if}
</Dialog>
