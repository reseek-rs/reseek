<script lang="ts">
  import BrushCleaningIcon from "@lucide/svelte/icons/brush-cleaning";
  import ChevronDownIcon from "@lucide/svelte/icons/chevron-down";
  import MessageSquareIcon from "@lucide/svelte/icons/message-square";
  import PlusIcon from "@lucide/svelte/icons/plus";
  import RotateCwIcon from "@lucide/svelte/icons/rotate-cw";
  import Trash2Icon from "@lucide/svelte/icons/trash-2";
  import XIcon from "@lucide/svelte/icons/x";

  import { MARK_FILTERS, type MarkFilter } from "#lib/analysis/marks.js";
  import { analyzerOffered } from "#lib/analysis/marks.svelte.js";
  import { app } from "#lib/app.svelte.js";
  import FilterHelp from "#lib/components/files/FilterHelp.svelte";
  import InspectorToggle from "#lib/components/inspector/InspectorToggle.svelte";
  import Button from "#lib/components/ui/Button.svelte";
  import * as Filter from "#lib/components/ui/filter/filter.js";
  import * as Menu from "#lib/components/ui/menu/menu.js";
  import { formatBytes, formatCount, formatSpeed } from "#lib/format.js";
  import type { ActiveFilter, Noun } from "#lib/lists/filtered.js";
  import { session } from "#lib/session.svelte.js";
  import { type BulkAction, SCOPES } from "#lib/transfers/bulk.js";
  import type { ViewSettings } from "#lib/transfers/grid/settings.svelte.js";
  import {
    DOWNLOAD_TOKENS,
    TRANSFER_TOKENS,
    type TransferFilters
  } from "#lib/transfers/grid/view.js";
  import {
    type ChipId,
    type Direction,
    isSucceeded,
    STATE_CHIPS,
    type TransferState
  } from "#lib/transfers/states.js";
  import type { Expansion } from "#lib/tree/expansion.svelte.js";

  import ViewMenu from "./ViewMenu.svelte";

  type Props = {
    direction: Direction;
    settings: ViewSettings;
    /** which groups of the tree layout are open */
    expansion: Expansion;
    /** how many transfers there are and each chip would show, null until they are known */
    counts: Record<ChipId | "all", number> | null;
    /** the filters on, the state and analysis chips' and the text's */
    filters: ActiveFilter[];
    /** how many downloads each analysis chip stands for; null on the uploads screen */
    markCounts: Record<MarkFilter, number> | null;
    /** what the filters hold */
    on: TransferFilters;
    onfilter: (next: Partial<TransferFilters>) => void;
    /** a bulk action is running, or there is nothing to act on */
    disabled: boolean;
    onbulk: (action: BulkAction, test: (state: TransferState) => boolean) => void;
    onadd: () => void;
    /** opens the message to every user in the list, on the uploads screen */
    onmessage: () => void;
  };

  let {
    direction,
    settings,
    expansion,
    counts,
    filters,
    markCounts,
    on,
    onfilter,
    disabled,
    onbulk,
    onadd,
    onmessage
  }: Props = $props();

  const write = $derived(session.can("ReadWrite"));
  const metrics = $derived(app.metrics?.[direction === "download" ? "downloads" : "uploads"]);

  const noun = $derived<Noun>(
    direction === "download" ? ["download", "downloads"] : ["upload", "uploads"]
  );
</script>

<div class="flex flex-col gap-2">
  <Filter.Bar {filters} total={counts?.all ?? null} {noun}>
    {#snippet text()}
      <div class="flex w-full items-center gap-1 md:w-auto">
        <Filter.Text bind:value={() => on.text, (text) => onfilter({ text })} {noun} />
        <FilterHelp
          intro="Every word must appear in the user's name or the path."
          more={
            direction === "download" ? [...TRANSFER_TOKENS, ...DOWNLOAD_TOKENS] : TRANSFER_TOKENS
          } />
      </div>
    {/snippet}
    <Filter.Panel {filters}>
      <Filter.Menu
        label="State"
        options={STATE_CHIPS.map((c) => ({ value: c.id, label: c.label, count: counts?.[c.id] }))}
        chosen={on.states}
        onchosen={(states) => onfilter({ states })} />
      {#if markCounts && analyzerOffered()}
        <Filter.Menu
          label="Analysis"
          single
          options={MARK_FILTERS.map((f) => ({
            value: f.id,
            label: f.label,
            count: markCounts[f.id]
          }))}
          chosen={on.analysis ? [on.analysis] : []}
          onchosen={([analysis]) => onfilter({ analysis: analysis ?? "" })} />
      {/if}
    </Filter.Panel>
    {#snippet view()}
      <ViewMenu {direction} {settings} {expansion} />
      <InspectorToggle compact />
    {/snippet}
    {#snippet actions()}
      {#if write}
        <Menu.Root>
          <Menu.Trigger {disabled}>
            {#snippet child({ props })}
              <Button icon="end" {...props} variant="outline" size="sm">
                Actions<ChevronDownIcon />
              </Button>
            {/snippet}
          </Menu.Trigger>
          <Menu.Content align="end">
            {#if direction === "download"}
              {#each SCOPES.retry as scope (scope.id)}
                <Menu.Item
                  disabled={!app.isServerConnected}
                  onSelect={() => onbulk("retry", scope.test)}>
                  <RotateCwIcon />{scope.label}
                </Menu.Item>
              {/each}
              <Menu.Separator />
            {/if}
            {#each SCOPES.cancel as scope (scope.id)}
              <Menu.Item onSelect={() => onbulk("cancel", scope.test)}>
                <XIcon />{scope.label}
              </Menu.Item>
            {/each}
            <Menu.Separator />
            {#each SCOPES.remove as scope (scope.id)}
              <Menu.Item onSelect={() => onbulk("remove", scope.test)}>
                <Trash2Icon />{scope.label}
              </Menu.Item>
            {/each}
            <Menu.Item disabled={!counts?.completed} onSelect={() => onbulk("remove", isSucceeded)}>
              <BrushCleaningIcon />Clear succeeded
            </Menu.Item>
            {#if direction === "upload"}
              <Menu.Separator />
              <Menu.Item onSelect={onmessage}><MessageSquareIcon />Message all</Menu.Item>
            {/if}
          </Menu.Content>
        </Menu.Root>
        {#if direction === "download"}
          <Button icon="start" size="sm" onclick={onadd}><PlusIcon />Add</Button>
        {/if}
      {/if}
    {/snippet}
  </Filter.Bar>
  {#if metrics}
    <p class="text-xs text-fg-muted tabular-nums">
      {formatCount(metrics.inProgress.files)} active ·
      {formatSpeed(metrics.inProgress.totalSpeed)} · {formatCount(metrics.queued.files)} queued ·
      {formatBytes(metrics.completed.bytes)} {direction === "download" ? "downloaded" : "uploaded"},
      {formatCount(metrics.completed.failed)}
      failed since reseek started
    </p>
  {/if}
</div>
