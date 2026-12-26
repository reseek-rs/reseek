<script lang="ts">
  import XIcon from "@lucide/svelte/icons/x";

  import type { Job } from "#lib/analysis/analysis.js";
  import { jobs } from "#lib/analysis/jobs.svelte.js";
  import Button from "#lib/components/ui/Button.svelte";
  import EmptyRow from "#lib/components/ui/EmptyRow.svelte";
  import MiddleTruncate from "#lib/components/ui/MiddleTruncate.svelte";
  import Progress from "#lib/components/ui/Progress.svelte";
  import Tooltip from "#lib/components/ui/Tooltip.svelte";
  import { toast } from "#lib/feedback/toast.svelte.js";
  import { getFileName, plural } from "#lib/format.js";
  import { ListWindow } from "#lib/lists/virtual.svelte.js";
  import { session } from "#lib/session.svelte.js";
  import { rem } from "#lib/ui/viewport.svelte.js";

  // the files waiting for or under analysis, with how far each is and a way to cancel it. The
  // toolbar this opens from keeps the queue current. The list scrolls under the heading
  const write = $derived(session.can("ReadWrite"));
  const waiting = $derived(jobs.list.filter((j) => j.state !== "running").length + jobs.backlog);
  // a batch can queue thousands; the window draws those in view
  const lines = new ListWindow<Job>(
    () => jobs.list,
    (j) => j.id,
    () => ({
      estimateSize: () => 2.25 * rem.px,
      overscan: 10,
      sizes: rem.px
    })
  );
  const cancelWaiting = async () => {
    const outcome = await jobs.cancelWaiting();
    if (!outcome.ok) toast(`Could not cancel the waiting files: ${outcome.error}`, "error");
  };
</script>

<section class="flex min-h-0 flex-col gap-1">
  <div class="flex shrink-0 flex-wrap items-center gap-x-2">
    <h3 class="flex-1 text-sm font-medium whitespace-nowrap">Analysis queue</h3>
    <!-- each listed file has its own cancel; the backlog has only this -->
    {#if write && (waiting > 1 || jobs.backlog)}
      <Button variant="ghost" size="sm" onclick={() => void cancelWaiting()}>
        Cancel {plural(waiting, "waiting file", "waiting files")}
      </Button>
    {/if}
  </div>
  {#if jobs.list.length}
    <div class="min-h-0 overflow-y-auto" {@attach lines.attach}>
      <ul class="relative" style:height={`${lines.total}px`} aria-label="Files in the queue">
        {#each lines.drawn as { line: job, start } (job.id)}
          <li
            class="absolute inset-x-0 top-0 flex h-9 items-center gap-2 text-sm"
            style:transform={`translateY(${start}px)`}>
            <Tooltip text={job.path} dense>
              {#snippet child({ props })}
                <span {...props} class="flex min-w-0 flex-1">
                  <MiddleTruncate text={getFileName(job.path)} />
                </span>
              {/snippet}
            </Tooltip>
            <span class="w-24 shrink-0 text-right text-xs text-fg-muted tabular-nums">
              {job.state === "running" ? `${Math.round((job.progress ?? 0) * 100)}%` : "Waiting"}
            </span>
            <Progress
              value={job.state === "running" ? (job.progress ?? 0) * 100 : null}
              label={`Analysis of ${getFileName(job.path)}`}
              class="w-20 shrink-0 max-sm:hidden" />
            {#if write}
              <Tooltip text={`Cancel analysis of ${getFileName(job.path)}`}>
                {#snippet child({ props })}
                  <Button
                    {...props}
                    variant="ghost"
                    size="icon-sm"
                    aria-label={`Cancel analysis of ${getFileName(job.path)}`}
                    onclick={() => void jobs.cancel(job.id)}>
                    <XIcon />
                  </Button>
                {/snippet}
              </Tooltip>
            {/if}
          </li>
        {/each}
      </ul>
    </div>
  {/if}
  {#if jobs.backlog}
    <p class="shrink-0 text-xs text-fg-muted tabular-nums">
      {plural(jobs.backlog, "more file joins", "more files join")} the queue as it empties
    </p>
  {:else if !jobs.list.length}
    <EmptyRow text="Nothing in the queue" />
  {/if}
</section>
