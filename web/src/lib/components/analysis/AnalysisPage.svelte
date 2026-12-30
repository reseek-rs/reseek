<script lang="ts">
  import ArrowLeftIcon from "@lucide/svelte/icons/arrow-left";
  import AudioLinesIcon from "@lucide/svelte/icons/audio-lines";
  import CircleHelpIcon from "@lucide/svelte/icons/circle-help";
  import RefreshCwIcon from "@lucide/svelte/icons/refresh-cw";
  import { Popover } from "bits-ui";

  import { NOT_ANALYZED, STALE } from "#lib/analysis/analysis.js";
  import { FileReport } from "#lib/analysis/report.svelte.js";
  import { shown } from "#lib/analysis/shown.svelte.js";
  import { trackOf } from "#lib/analysis/track.js";
  import Button from "#lib/components/ui/Button.svelte";
  import EmptyState from "#lib/components/ui/EmptyState.svelte";
  import Notice from "#lib/components/ui/Notice.svelte";
  import Skeleton from "#lib/components/ui/Skeleton.svelte";
  import Tooltip from "#lib/components/ui/Tooltip.svelte";
  import { FILE_ACTIONS as A } from "#lib/files/actions.js";
  import { getFileName } from "#lib/format.js";
  import { href } from "#lib/nav.js";
  import { session } from "#lib/session.svelte.js";
  import { useCrumbs } from "#lib/shell/crumbs.svelte.js";
  import { safeArea } from "#lib/ui/safearea.svelte.js";

  import AnalysisGuide from "./AnalysisGuide.svelte";
  import AnalysisProgress from "./AnalysisProgress.svelte";
  import Judgment from "./Judgment.svelte";
  import Reading from "./Reading.svelte";
  import SpectrogramView from "./SpectrogramView.svelte";

  // one file edge to edge: its name, Back and the guide, then the viewer with the judgment and
  // the reading beside it. A screen showing a plot is never shorter than a phone shows one, so
  // the plot stays readable and the screen scrolls in a short window
  const analyzed = new FileReport(() => shown.file?.target ?? null, true);

  const loaded = $derived(shown.file);
  const report = $derived(analyzed.report);
  const scope = $derived(analyzed.scope);
  const plotted = $derived(!!scope && !analyzed.error);
  const job = $derived(analyzed.job);
  const write = $derived(session.can("readWrite"));
  const path = $derived(
    report?.relativePath ??
      job?.relativePath ??
      (loaded?.target.kind === "file" ? loaded.target.path : null)
  );
  const name = $derived(loaded?.name ?? (path && getFileName(path)));
  const track = $derived(loaded && report ? trackOf(loaded.target, report.relativePath) : null);

  useCrumbs(() => [{ label: "Spectrogram" }, ...(name ? [{ label: name }] : [])]);
</script>

{#snippet lists()}
  <div class="flex flex-wrap justify-center gap-inline">
    <Button variant="outline" size="sm" href={href("/downloads")}>Downloads</Button>
    <Button variant="outline" size="sm" href={href("/system/files")}>Files</Button>
  </div>
{/snippet}

{#if !loaded}
  <EmptyState
    icon={AudioLinesIcon}
    title="No file open"
    description="Spectrograms open from Downloads and Files"
    action={lists} />
{:else}
  <section
    aria-label="Spectrogram"
    class={["flex min-w-0 flex-col max-md:min-h-72 md:h-full", plotted && "md:min-h-120"]}>
    <header class="flex min-h-9 shrink-0 items-center gap-2 border-b px-3 py-0.5">
      <Button icon="start" variant="ghost" size="sm" class="shrink-0" onclick={() => shown.back()}>
        <ArrowLeftIcon />Back
      </Button>
      {#if name}
        <Tooltip text={path ?? name} clipped={!path}>
          {#snippet child({ props })}
            <h2
              {...props}
              dir="auto"
              class="line-clamp-2 min-w-0 text-sm font-medium wrap-anywhere">
              {name}
            </h2>
          {/snippet}
        </Tooltip>
      {:else if report === undefined}
        <Skeleton class="h-4 w-48" />
      {:else}
        <h2 class="text-sm font-medium">A finished download</h2>
      {/if}
      <Popover.Root>
        <Popover.Trigger>
          {#snippet child({ props })}
            <Button icon="start" {...props} variant="ghost" size="sm" class="ml-auto shrink-0">
              <CircleHelpIcon />Guide
            </Button>
          {/snippet}
        </Popover.Trigger>
        <Popover.Portal>
          <Popover.Content
            align="end"
            sideOffset={6}
            collisionPadding={safeArea.padding(8)}
            class="z-50 flex max-h-(--bits-popover-content-available-height) w-[min(30rem,calc(100vw-2rem))] flex-col overflow-y-auto rounded-card border bg-overlay p-3 shadow-raised outline-none data-[state=closed]:animate-popover-out data-[state=open]:animate-popover-in">
            <AnalysisGuide />
          </Popover.Content>
        </Popover.Portal>
      </Popover.Root>
    </header>
    <div class="flex flex-col gap-2 px-3 py-2 md:min-h-0 md:flex-1 md:overflow-y-auto">
      {#if job}<AnalysisProgress {job} />{/if}
      {#if analyzed.error}
        <Notice kind="error">
          {analyzed.error}
          {#snippet action()}
            <Button variant="outline" size="sm" onclick={() => void analyzed.load()}>Retry</Button>
          {/snippet}
        </Notice>
      {:else if report === undefined}
        <Skeleton class="h-40" />
      {:else if report === null}
        {#if !job}
          <p class="text-sm text-fg-muted">{NOT_ANALYZED}</p>
          {#if write}
            <Button
              icon="start"
              variant="outline"
              size="sm"
              class="self-start"
              onclick={() => void analyzed.analyze(false)}>
              <A.analyze.icon />{A.analyze.label}
            </Button>
          {/if}
        {/if}
      {:else if report.stale}
        {#if !job}
          <p class="text-sm text-fg-muted">{STALE}</p>
          {#if write}
            <Button
              icon="start"
              variant="outline"
              size="sm"
              class="self-start"
              onclick={() => void analyzed.analyze(true)}>
              <RefreshCwIcon />Analyze again
            </Button>
          {/if}
        {/if}
        <Judgment target={loaded.target} {report} onsaved={() => void analyzed.load()} />
      {:else}
        {#snippet beside()}
          <Judgment target={loaded.target} {report} onsaved={() => void analyzed.load()} />
          <Reading {report} />
          {#if write && !job}
            <Button
              icon="start"
              variant="outline"
              size="sm"
              class="self-start"
              onclick={() => void analyzed.analyze(true)}>
              <RefreshCwIcon />Analyze again
            </Button>
          {/if}
        {/snippet}
        {#if scope}
          <!-- a file or a new report starts the viewer over, and stops its sound -->
          {#key scope}
            <SpectrogramView {scope} {track} aside={beside} />
          {/key}
        {:else}
          <p class="text-sm">{report.summary}</p>
          <!-- with no plot, what kept the analyzer from reading the file stays in view -->
          {#if report.limitations.length}
            <ul class="list-disc pl-5 text-sm text-fg-muted">
              {#each report.limitations as limit (limit)}<li>{limit}</li>{/each}
            </ul>
          {/if}
          {@render beside()}
        {/if}
      {/if}
    </div>
  </section>
{/if}
