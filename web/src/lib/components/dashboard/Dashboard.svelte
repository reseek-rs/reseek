<script lang="ts">
  import { untrack } from "svelte";

  import type { Schemas } from "#lib/api/client.js";
  import { app } from "#lib/app.svelte.js";
  import SearchBar from "#lib/components/search/SearchBar.svelte";
  import Card from "#lib/components/ui/Card.svelte";
  import Segmented from "#lib/components/ui/Segmented.svelte";
  import Skeleton from "#lib/components/ui/Skeleton.svelte";
  import { dashboardPrefs } from "#lib/dashboard/prefs.svelte.js";
  import {
    chartData,
    FINISHED_RELOAD_MS,
    finishedOf,
    RANGES,
    reports,
    windowOf
  } from "#lib/dashboard/reports.js";
  import { VIEWS } from "#lib/dashboard/series.js";
  import { Freeze, heldBy } from "#lib/lists/interaction.svelte.js";
  import { keepCurrent } from "#lib/live/keep.svelte.js";

  import AreaChart from "./AreaChart.svelte";
  import Errors from "./Errors.svelte";
  import Glance from "./Glance.svelte";
  import Leaderboard from "./Leaderboard.svelte";
  import Outcomes from "./Outcomes.svelte";
  import StatTiles from "./StatTiles.svelte";
  import TopDirectories from "./TopDirectories.svelte";

  // the home page: a search, what moves now, and the history of the chosen range
  type Tab = "users" | "content" | "errors";

  /** when the window ends: set when the range is chosen and at each reload */
  let now = $state(Date.now());
  const span = $derived(windowOf(dashboardPrefs.range, now));
  // a name's card open in the statistics holds the reload that would reorder them
  const freeze = new Freeze();
  let reloaded = 0;
  const reload = keepCurrent(
    () => {
      reloaded = Date.now();
      now = reloaded;
    },
    undefined,
    freeze
  );

  // a transfer that finishes shows in the reports: a reload follows, at most every 30 s
  let counted: number | null = null;
  let due: ReturnType<typeof setTimeout> | undefined;
  $effect(() => {
    const finished = finishedOf(app.metrics);
    untrack(() => {
      const more = finished !== null && counted !== null && finished > counted;
      counted = finished;
      if (!more || due) return;
      due = setTimeout(
        () => {
          due = undefined;
          reload();
        },
        Math.max(0, reloaded + FINISHED_RELOAD_MS - Date.now())
      );
    });
  });
  $effect(() => () => clearTimeout(due));

  let summary = $state.raw<Schemas["SummaryReport"] | null>(null);
  let summaryError = $state("");
  let histogram = $state.raw<Record<string, Schemas["DirectionSummaries"]> | null>(null);
  let histogramError = $state("");
  let directories = $state.raw<Schemas["DirectoryCount"][] | null>(null);
  let directoriesError = $state("");
  let tab = $state<Tab>("users");
  const view = $derived(VIEWS.find((v) => v.id === dashboardPrefs.view)!);

  // each report loads on its own, so one failing never blanks the others; what loaded before
  // stays until the new answer is here
  let asked = 0;
  $effect(() => {
    const w = span;
    const at = ++asked;
    untrack(() => {
      void reports.summary(w).then((o) => {
        if (at !== asked) return;
        if (o.ok) [summary, summaryError] = [o.data, ""];
        else summaryError = o.error;
      });
      void reports.histogram(w, w.buckets).then((o) => {
        if (at !== asked) return;
        if (o.ok) [histogram, histogramError] = [o.data, ""];
        else histogramError = o.error;
      });
      void reports.directories(w).then((o) => {
        if (at !== asked) return;
        if (o.ok) [directories, directoriesError] = [o.data.items, ""];
        else directoriesError = o.error;
      });
    });
  });

  const data = $derived(histogram ? chartData(histogram) : []);
</script>

<SearchBar />

<Glance />

<Segmented
  class="self-start"
  options={RANGES.map((r) => ({ id: r.label, label: r.label }))}
  bind:value={
    () => dashboardPrefs.range,
    (range) => {
      dashboardPrefs.range = range;
      now = Date.now();
    }
  }
  label="Time range"
  size="sm" />

{#if summaryError}<p class="text-sm text-danger">Could not load totals: {summaryError}</p>{/if}
{#if summary}
  <StatTiles {summary} />
{:else if !summaryError}
  <Skeleton class="h-24" />
{/if}

<div class="grid grid-cols-[minmax(0,1fr)] gap-section lg:grid-cols-[minmax(0,2fr)_minmax(0,1fr)]">
  <Card title="Transfers over time">
    {#snippet action()}
      <Segmented
        options={VIEWS}
        bind:value={dashboardPrefs.view}
        label="What the chart measures"
        class="flex-wrap max-sm:grid max-sm:w-full max-sm:grid-cols-3" />
    {/snippet}
    {#if histogramError}
      <p class="text-sm text-danger">Could not load history: {histogramError}</p>
    {/if}
    {#if histogram}
      <AreaChart {data} {view} bind:hidden={dashboardPrefs.hidden} label="Transfers over time" />
    {:else if !histogramError}
      <Skeleton class="h-52" />
    {/if}
  </Card>
  <Card title="Transfer outcomes">
    {#if summary}
      <Outcomes {summary} />
    {:else if summaryError}
      <p class="text-sm text-danger">Could not load outcomes: {summaryError}</p>
    {:else}
      <Skeleton class="h-28" />
    {/if}
  </Card>
</div>

<nav aria-label="Statistics" class="flex gap-1">
  {#each
    [
      { id: "users", title: "Users" },
      { id: "content", title: "Folders" },
      { id: "errors", title: "Errors" }
    ] as t (t.id)
  }
    <button
      type="button"
      aria-current={tab === t.id ? "page" : undefined}
      class="nav-tab"
      onclick={() => (tab = t.id as Tab)}>
      {t.title}
    </button>
  {/each}
</nav>

<Card {@attach heldBy(freeze)}>
  {#if tab === "users"}
    <Leaderboard {span} range={dashboardPrefs.range} />
  {:else if tab === "content"}
    {#if directoriesError}
      <p class="text-sm text-danger">Could not load top folders: {directoriesError}</p>
    {/if}
    <TopDirectories rows={directories} />
  {:else}
    <Errors {span} {data} />
  {/if}
</Card>
