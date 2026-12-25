<script lang="ts">
  import RefreshCwIcon from "@lucide/svelte/icons/refresh-cw";
  import XIcon from "@lucide/svelte/icons/x";
  import { tick } from "svelte";

  import type { SlotId } from "#lib/analysis/address.js";
  import { NOT_ANALYZED, STALE } from "#lib/analysis/analysis.js";
  import type { FileReport } from "#lib/analysis/report.svelte.js";
  import { slots } from "#lib/analysis/slots.svelte.js";
  import { trackOf } from "#lib/analysis/track.js";
  import Badge from "#lib/components/ui/Badge.svelte";
  import Button from "#lib/components/ui/Button.svelte";
  import Notice from "#lib/components/ui/Notice.svelte";
  import Progress from "#lib/components/ui/Progress.svelte";
  import Skeleton from "#lib/components/ui/Skeleton.svelte";
  import Tooltip from "#lib/components/ui/Tooltip.svelte";
  import { toast } from "#lib/feedback/toast.svelte.js";
  import { FILE_ACTIONS as A } from "#lib/files/actions.js";
  import { getFileName } from "#lib/format.js";
  import { session } from "#lib/session.svelte.js";

  import AnalysisProgress from "./AnalysisProgress.svelte";
  import EmptySlot from "./EmptySlot.svelte";
  import Judgment from "./Judgment.svelte";
  import Reading from "./Reading.svelte";
  import SpectrogramView from "./SpectrogramView.svelte";

  // one of the page's two rows, always there: empty, receiving a file, or showing one with its
  // judgment and reading beside it. All of it is a drop area, which a filled row is too. A row
  // showing a plot is tall enough for one as tall as a phone shows it
  type Props = { id: SlotId; analyzed: FileReport };

  let { id, analyzed }: Props = $props();

  const letter = $derived(id.toUpperCase());
  const loaded = $derived(slots[id]);
  const sending = $derived(slots.sending[id]);
  const local = $derived(slots.local(id));
  const report = $derived(analyzed.report);
  const scope = $derived(analyzed.scope);
  const plotted = $derived(!!scope && !analyzed.error);
  const job = $derived(analyzed.job);
  const write = $derived(session.can("ReadWrite"));
  const path = $derived(
    report?.relativePath ??
      job?.relativePath ??
      (loaded?.target.kind === "file" ? loaded.target.path : null)
  );
  const name = $derived(loaded?.name ?? (path && getFileName(path)));
  const track = $derived(loaded && report ? trackOf(loaded.target, report.relativePath) : null);

  let section = $state<HTMLElement | null>(null);
  /** Puts focus on the slot once it has changed, as the control that had it is gone */
  const refocus = () => void tick().then(() => section?.focus());
  const clear = () => {
    slots.clear(id);
    refocus();
  };

  /** a file dragged over the slot, which a drag across its children keeps counted */
  let depth = 0;
  let over = $state(false);
  const carriesFiles = (e: DragEvent) => !!e.dataTransfer?.types.includes("Files");
  const entered = (e: DragEvent) => {
    if (!carriesFiles(e)) return;
    e.preventDefault();
    depth++;
    over = true;
  };
  const moved = (e: DragEvent) => {
    if (carriesFiles(e)) e.preventDefault();
  };
  const left = () => {
    depth = Math.max(0, depth - 1);
    over = depth > 0;
  };
  const dropped = (e: DragEvent) => {
    e.preventDefault();
    depth = 0;
    over = false;
    const [file] = e.dataTransfer?.files ?? [];
    if (!file) return;
    if (e.dataTransfer?.items[0]?.webkitGetAsEntry()?.isDirectory) {
      return void toast("Drop a single file", "error");
    }
    if (!write) return void toast("Uploading needs write access", "error");
    slots.upload(id, file);
  };
</script>

<section
  bind:this={section}
  tabindex="-1"
  aria-label={`Slot ${letter}`}
  class={[
    "relative flex min-w-0 flex-col max-md:min-h-72",
    plotted ? "md:min-h-120" : "md:min-h-60",
    over && "outline-2 -outline-offset-2 outline-accent"
  ]}
  ondragenter={entered}
  ondragover={moved}
  ondragleave={left}
  ondrop={dropped}>
  {#if sending}
    {const percent = $derived(Math.round(sending.sent * 100))}
    <div class="flex flex-1 items-center justify-center p-3">
      <div class="flex w-full max-w-2xl items-center gap-3 text-sm">
        <span class="font-medium">{letter}</span>
        <div class="flex min-w-0 flex-1 flex-col gap-1">
          <span class="truncate">Uploading {sending.name}: {percent}%</span>
          <Progress value={percent} label={`Uploading ${sending.name}`} />
        </div>
        <Button icon="start" variant="outline" size="sm" onclick={() => slots.cancel(id)}>
          <XIcon />Cancel
        </Button>
      </div>
    </div>
  {:else if !loaded}
    <EmptySlot {id} onpicked={refocus} />
  {:else}
    <header class="flex min-h-9 shrink-0 items-center gap-2 border-b px-3 py-0.5">
      <span class="font-medium">{letter}</span>
      {#if name || report === undefined}
        {#if name}
          <Tooltip text={local ? name : (path ?? name)} clipped={local || !path}>
            {#snippet child({ props })}
              <h2
                {...props}
                dir="auto"
                class="line-clamp-2 min-w-0 text-sm font-medium wrap-anywhere">
                {name}
              </h2>
            {/snippet}
          </Tooltip>
        {:else}
          <Skeleton class="h-4 w-48" />
        {/if}
      {:else}
        <h2 class="text-sm font-medium">A finished download</h2>
      {/if}
      {#if local}
        <Badge tone="info" class="shrink-0">Local file</Badge>
      {/if}
      <Button
        icon="start"
        variant="ghost"
        size="sm"
        class="ml-auto shrink-0"
        aria-label={`Clear slot ${letter}`}
        onclick={clear}>
        <XIcon />Clear
      </Button>
    </header>
    <div class="flex flex-col gap-2 px-3 py-2 md:min-h-0 md:flex-1 md:overflow-y-auto">
      {#if job}<AnalysisProgress {job} />{/if}
      {#if analyzed.error}
        <Notice kind="error">
          {analyzed.error}
          {#snippet action()}
            <Button variant="ghost" size="sm" onclick={() => void analyzed.load()}>Retry</Button>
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
        {#if !local}
          <Judgment target={loaded.target} {report} onsaved={() => void analyzed.load()} />
        {/if}
      {:else}
        {#snippet beside()}
          {#if !local}
            <Judgment target={loaded.target} {report} onsaved={() => void analyzed.load()} />
          {/if}
          <Reading {report} />
          {#if write && !job}
            <Button
              icon="start"
              variant="ghost"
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
  {/if}
</section>
