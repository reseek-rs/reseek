<script lang="ts">
  import { page } from "$app/state";
  import { untrack } from "svelte";

  import { type Report, type Target, VERDICTS } from "#lib/analysis/analysis.js";
  import { jobs } from "#lib/analysis/jobs.svelte.js";
  import { marks } from "#lib/analysis/marks.svelte.js";
  import { slots } from "#lib/analysis/slots.svelte.js";
  import { api } from "#lib/api/client.js";
  import LoadError from "#lib/components/LoadError.svelte";
  import EmptyRow from "#lib/components/ui/EmptyRow.svelte";
  import MiddleTruncate from "#lib/components/ui/MiddleTruncate.svelte";
  import PageFooter from "#lib/components/ui/PageFooter.svelte";
  import Skeleton from "#lib/components/ui/Skeleton.svelte";
  import Time from "#lib/components/ui/Time.svelte";
  import Tooltip from "#lib/components/ui/Tooltip.svelte";
  import { FILE_ACTIONS as A } from "#lib/files/actions.js";
  import { getFileName } from "#lib/format.js";
  import { showAddress } from "#lib/lists/address.svelte.js";
  import { Paged } from "#lib/lists/paged.svelte.js";
  import { placeIn, withPlace } from "#lib/lists/pages.js";
  import { route } from "#lib/nav.js";
  import { call } from "#lib/request.js";

  import AnalysisMark from "./AnalysisMark.svelte";

  // the files analyzed, newest first, each one a click from the first slot, under its empty
  // placeholder. The list scrolls on its own, in what room the row leaves it, and its page sits
  // in the address beside the slots
  const FILES = ["file", "files"] as const;

  const paged = new Paged({
    key: (r: Report) => r.path,
    query: () => ({}),
    place: () => placeIn(route(page.url).query),
    onplace: (place) => void showAddress("/analysis", withPlace(route(page.url).query, place)),
    read: (_, at) => call(() => api.GET("/api/v0/analysis", { params: { query: at } }))
  });
  $effect(() => jobs.retain());
  $effect(() => marks.retain());
  // a job finishing adds a report. The first read is the list's own
  $effect(() => {
    void jobs.finished;
    untrack(() => {
      if (paged.loaded) void paged.load();
    });
  });

  const target = (r: Report): Target => ({ kind: "file", root: r.root, path: r.relativePath });
</script>

<section
  class="flex min-h-0 w-full max-w-2xl flex-col gap-1 max-md:max-h-80"
  aria-label="Recent results">
  <h2 class="shrink-0 text-sm font-medium">Recent results</h2>
  <LoadError loader={paged} />
  {#if !paged.loaded}
    <Skeleton class="h-24" />
  {:else if !paged.items.length && !paged.error}
    <EmptyRow text="No files analyzed yet" />
  {:else}
    <ul class="flex min-h-0 flex-col overflow-y-auto">
      {#each paged.items as report (report.path)}
        {const name = $derived(getFileName(report.relativePath))}
        {const mark = $derived(marks.file(report.root, report.relativePath))}
        <li class="pick-row">
          <Tooltip text={report.relativePath} dense>
            {#snippet child({ props })}
              <button
                {...props}
                type="button"
                class="flex min-h-9 w-full min-w-0 items-center gap-2 px-2 text-left text-sm"
                aria-label={`${A.openAnalysis.label}: ${name}`}
                onclick={() => slots.open(target(report), name)}>
                <MiddleTruncate text={name} class="flex-1" />
                <AnalysisMark mark={mark?.judgment ? mark : undefined} />
                <span class="shrink-0 text-xs text-fg-muted max-sm:hidden">
                  {report.stale ? "Analyzed by an older version" : VERDICTS[report.verdict]}
                </span>
                <span class="shrink-0 text-xs text-fg-muted max-md:hidden">
                  <Time at={report.analyzedAt} />
                </span>
              </button>
            {/snippet}
          </Tooltip>
        </li>
      {/each}
    </ul>
    <PageFooter
      place={{ page: paged.page, size: paged.size }}
      total={paged.total}
      noun={FILES}
      onplace={(place) => paged.go(place)} />
  {/if}
</section>
