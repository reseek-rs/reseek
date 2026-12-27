<script lang="ts">
  import BrushCleaningIcon from "@lucide/svelte/icons/brush-cleaning";
  import ListChecksIcon from "@lucide/svelte/icons/list-checks";
  import Trash2Icon from "@lucide/svelte/icons/trash-2";
  import { tick, untrack } from "svelte";

  import { app } from "#lib/app.svelte.js";
  import ErrorSegment from "#lib/components/ErrorSegment.svelte";
  import Button from "#lib/components/ui/Button.svelte";
  import EmptyState from "#lib/components/ui/EmptyState.svelte";
  import * as Filter from "#lib/components/ui/filter/filter.js";
  import Skeleton from "#lib/components/ui/Skeleton.svelte";
  import { Busy } from "#lib/feedback/busy.svelte.js";
  import { confirmation } from "#lib/feedback/confirm.svelte.js";
  import { plural } from "#lib/format.js";
  import {
    filtered,
    JOB_KINDS,
    KIND_LABELS,
    STARTER_KINDS,
    STARTER_LABELS,
    STATE_FILTERS,
    STATE_IDS
  } from "#lib/jobs/jobs.js";
  import { jobs, jobsSeen } from "#lib/jobs/jobs.svelte.js";
  import { ListAddress, listField, textField } from "#lib/lists/address.svelte.js";
  import { type ActiveFilter, typedFilter } from "#lib/lists/filtered.js";
  import { heldBy } from "#lib/lists/interaction.svelte.js";
  import { keepCurrent } from "#lib/live/keep.svelte.js";
  import { session } from "#lib/session.svelte.js";

  import JobRow from "./JobRow.svelte";
  import SchedulesCard from "./SchedulesCard.svelte";

  // every job, the running and paused ones first, then those waiting, then the ended ones newest
  // first, under the schedules. The filters are in the address, and its `job` opens one job's
  // parts, as a link from elsewhere asks
  type Props = {
    query: URLSearchParams;
    /** puts another address in its place */
    onquery: (query: URLSearchParams) => void;
  };
  let { query, onquery }: Props = $props();

  // a name's card open in the list holds its rows and its reload
  keepCurrent(() => void jobs.load(), undefined, jobs.rows.freeze);
  void jobs.load();
  // the page shows every failure while it is open, so the bottom bar's mark clears; the
  // daemon's own time of the last failure is kept, so no clock is compared with another
  $effect(() => {
    const last = app.state?.jobs.lastFailedAt;
    if (last) jobsSeen.at = last;
  });

  const write = $derived(session.can("ReadWrite"));
  const busy = new Busy();

  const address = new ListAddress(
    {
      text: textField("q"),
      kinds: listField("kind", JOB_KINDS),
      states: listField("state", STATE_IDS),
      starters: listField("starter", STARTER_KINDS)
    },
    () => query,
    (next) => onquery(next)
  );
  const { text: typed, kinds, states, starters } = $derived(address.at);
  const all = $derived(jobs.list);
  const listed = $derived(filtered(all, { kinds, states, starters, text: typed }));
  const ended = $derived(all.filter((j) => j.state === "ended").length);

  let opened = $state<string | null>(null);
  /** Opens the job `id` and brings its row into view */
  const focus = (id: string) => {
    opened = id;
    void tick().then(() =>
      document.getElementById(`job-${id}`)?.scrollIntoView({ block: "center" })
    );
  };
  // a link to a job opens it once its row is there, which a cold load waits for. The link points
  // once: it leaves the address, so Jobs comes back where it was left
  const shown = $derived(query.get("job"));
  $effect(() => {
    if (!shown || !jobs.rows.get(shown)) return;
    const id = shown;
    untrack(() => {
      focus(id);
      const next = new URLSearchParams(query);
      next.delete("job");
      onquery(next);
    });
  });
  const toggle = (id: string) => (opened = opened === id ? null : id);

  const JOBS = ["job", "jobs"] as const;
  let toolbar = $state<HTMLElement | null>(null);
  const refocus = () => toolbar?.querySelector("input")?.focus();
  const filters = $derived<ActiveFilter[]>([
    ...typedFilter(typed, () => address.filter({ text: "" })),
    ...kinds.map((k) => ({
      id: `kind:${k}`,
      label: KIND_LABELS[k],
      clear: () => address.filter({ kinds: address.at.kinds.filter((v) => v !== k) })
    })),
    ...states.map((s) => ({
      id: `state:${s}`,
      label: STATE_FILTERS.find((f) => f.id === s)!.label,
      clear: () => address.filter({ states: address.at.states.filter((v) => v !== s) })
    })),
    ...starters.map((s) => ({
      id: `starter:${s}`,
      label: `Started by ${STARTER_LABELS[s].toLowerCase()}`,
      clear: () => address.filter({ starters: address.at.starters.filter((v) => v !== s) })
    }))
  ]);

  const flip = <T>(list: T[], value: T) =>
    list.includes(value) ? list.filter((v) => v !== value) : [...list, value];

  const clearEnded = () =>
    confirmation.ask({
      title: "Clear finished jobs?",
      body: `${plural(ended, "finished job", "finished jobs")} will be removed. Running and queued jobs stay.`,
      confirm: "Clear",
      run: () => void busy.run(() => jobs.clearEnded(), "Finished jobs cleared")
    });
</script>

<div class="flex flex-col gap-section">
  <SchedulesCard onshow={focus} />

  <Filter.Bar bind:ref={toolbar} {filters} total={jobs.loaded ? all.length : null} noun={JOBS}>
    {#snippet text()}
      <Filter.Text
        bind:value={() => address.at.text, (value) => address.filter({ text: value })}
        noun={JOBS} />
    {/snippet}
    <Filter.Panel {filters}>
      <Filter.Group label="Kind">
        {#each JOB_KINDS as kind (kind)}
          <Filter.Chip
            pressed={kinds.includes(kind)}
            count={all.filter((j) => j.kind === kind).length}
            onclick={() => address.filter({ kinds: flip(kinds, kind) })}>
            {KIND_LABELS[kind]}
          </Filter.Chip>
        {/each}
      </Filter.Group>
      <Filter.Menu
        label="State"
        options={STATE_FILTERS.map((s) => ({ value: s.id, label: s.label }))}
        chosen={states}
        onchosen={(chosen) => address.filter({ states: chosen })} />
      <Filter.Menu
        label="Started by"
        options={STARTER_KINDS.map((s) => ({ value: s, label: STARTER_LABELS[s] }))}
        chosen={starters}
        onchosen={(chosen) => address.filter({ starters: chosen })} />
    </Filter.Panel>
    {#snippet actions()}
      {#if write && ended}
        <Button
          icon="start"
          size="sm"
          variant="outline"
          disabled={busy.running}
          onclick={clearEnded}>
          <BrushCleaningIcon />Clear finished
        </Button>
      {/if}
    {/snippet}
  </Filter.Bar>

  {#if jobs.loaded}
    <Filter.Summary {filters} shown={listed.length} total={all.length} noun={JOBS} {refocus} />
  {/if}

  {#if jobs.error && !all.length}
    <ErrorSegment caption={jobs.error} retry={() => void jobs.load()} retryLabel="Retry" />
  {:else if !jobs.loaded}
    <Skeleton class="h-48" />
  {:else if !all.length}
    <EmptyState
      icon={ListChecksIcon}
      title="No jobs"
      description="Downloads, share scans, analyses and cleanups appear here" />
  {:else if !listed.length}
    <Filter.Empty {filters} total={all.length} noun={JOBS} {refocus} />
  {:else}
    <!-- the rows share the list's columns, so rows with different actions line up -->
    <ul
      {@attach heldBy(jobs.rows.freeze)}
      class="grid grid-cols-[auto_minmax(0,1fr)] gap-x-3 divide-y overflow-hidden rounded-card border bg-surface text-sm md:grid-cols-[auto_minmax(0,2fr)_minmax(0,1fr)_minmax(0,1fr)_auto]">
      {#each listed as job (job.id)}
        <li id={`job-${job.id}`} class="col-span-full grid grid-cols-subgrid list-row">
          <JobRow {job} open={opened === job.id} ontoggle={() => toggle(job.id)} />
        </li>
      {/each}
    </ul>
  {/if}
</div>
