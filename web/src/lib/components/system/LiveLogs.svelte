<script lang="ts">
  import ChevronDownIcon from "@lucide/svelte/icons/chevron-down";
  import CopyIcon from "@lucide/svelte/icons/copy";
  import EraserIcon from "@lucide/svelte/icons/eraser";
  import PauseIcon from "@lucide/svelte/icons/pause";
  import PlayIcon from "@lucide/svelte/icons/play";
  import { onDestroy } from "svelte";
  import { SvelteSet } from "svelte/reactivity";

  import { api, type Schemas } from "#lib/api/client.js";
  import Button from "#lib/components/ui/Button.svelte";
  import EmptyRow from "#lib/components/ui/EmptyRow.svelte";
  import * as Filter from "#lib/components/ui/filter/filter.js";
  import * as Menu from "#lib/components/ui/menu/menu.js";
  import Notice from "#lib/components/ui/Notice.svelte";
  import Time from "#lib/components/ui/Time.svelte";
  import Tooltip from "#lib/components/ui/Tooltip.svelte";
  import { copyText } from "#lib/feedback/clipboard.svelte.js";
  import { formatCount } from "#lib/format.js";
  import { ListAddress, listField, textField } from "#lib/lists/address.svelte.js";
  import { type ActiveFilter, typedFilter } from "#lib/lists/filtered.js";
  import { Freeze, freezesWhileUsed } from "#lib/lists/interaction.svelte.js";
  import { ListControl } from "#lib/lists/list.svelte.js";
  import { matcher } from "#lib/lists/match.js";
  import { ListWindow } from "#lib/lists/virtual.svelte.js";
  import { Woken } from "#lib/lists/wake.js";
  import { keepCurrent } from "#lib/live/keep.svelte.js";
  import { live } from "#lib/live/live.svelte.js";
  import { call } from "#lib/request.js";
  import { settings } from "#lib/settings.svelte.js";
  import {
    isShown,
    LEVEL,
    LEVELS,
    levelLabel,
    type Line,
    logLine,
    logTime,
    numbered
  } from "#lib/system/logs.js";
  import { clock } from "#lib/ui/clock.svelte.js";
  import { rem } from "#lib/ui/viewport.svelte.js";

  // the daemon's newest log records as they are written, newest first, with the text and the
  // levels hidden in the address
  type Props = {
    /** the address, which holds the text and the levels hidden */
    query: URLSearchParams;
    /** puts another address in its place */
    onquery: (query: URLSearchParams) => void;
  };
  let { query, onquery }: Props = $props();

  const MAX = 500;
  const LINES = ["line", "lines"] as const;
  const ALL_LEVELS = LEVELS.map((l) => l.level);

  const address = new ListAddress(
    { text: textField("q"), hidden: listField("hide", ALL_LEVELS) },
    () => query,
    (next) => onquery(next)
  );
  const { text: typed, hidden } = $derived(address.at);
  const levels = $derived(ALL_LEVELS.filter((l) => !hidden.includes(l)));

  let lines = $state.raw<Line[]>([]);
  let paused = $state(false);
  let waiting = $state.raw<Line[]>([]);
  let error = $state("");

  /** lines Clear took away, still matched so a reload does not bring them back */
  let cleared: Line[] = [];
  const freeze = new Freeze();
  /** how many lines the list keeps: all of them while the user holds it */
  const cap = () => (freeze.frozen ? undefined : MAX);

  // the snapshot a reopened stream sends replaces the list, keeping the rows of the records
  // already shown. While paused the list stays, and the snapshot's records not held yet join the
  // waiting ones, which can be older than the daemon's buffer
  const take = (records: Schemas["LogRecord"][]) => {
    if (paused) {
      const known = [...waiting, ...lines, ...cleared];
      const held = new Set(known.map((l) => l.seq));
      const fresh = numbered(records, known).filter((l) => !held.has(l.seq));
      waiting = [...fresh.toReversed(), ...waiting].slice(0, MAX);
      return;
    }
    lines = numbered(records, [...waiting, ...lines])
      .toReversed()
      .slice(0, cap());
    waiting = [];
    cleared = [];
  };
  // a background read adds the records not shown yet, in time order, and removes nothing: the
  // daemon keeps fewer records than the list does
  const merge = (records: Schemas["LogRecord"][]) => {
    const known = [...waiting, ...lines, ...cleared];
    const seqs = new Set(known.map((l) => l.seq));
    const fresh = numbered(records, known).filter((l) => !seqs.has(l.seq));
    if (!fresh.length) return;
    lines = [...fresh.toReversed(), ...lines]
      .toSorted((a, b) => Date.parse(b.record.timestamp) - Date.parse(a.record.timestamp))
      .slice(0, cap());
  };
  const reload = async () => {
    const outcome = await call(() => api.GET("/api/v0/logs/live"));
    if (outcome.ok) {
      error = "";
      merge(outcome.data);
    } else error = outcome.error;
  };
  keepCurrent(
    () => {
      if (!paused) void reload();
    },
    () => "logs",
    freeze
  );
  void reload();
  $effect(() => live.on("logs.buffer", take));
  $effect(() =>
    live.on("logs.record", (record) => {
      if (isShown(record, waiting) || isShown(record, lines)) return;
      const line = logLine(record);
      if (paused) waiting = [line, ...waiting].slice(0, MAX);
      // the oldest rows go only once nobody is selecting in or pressing on the list
      else lines = [line, ...lines].slice(0, cap());
    })
  );

  const resume = () => {
    lines = [...waiting, ...lines].slice(0, MAX);
    waiting = [];
    paused = false;
  };

  const shown = $derived.by(() => {
    const matches = matcher(typed);
    return lines.filter(
      (l) => levels.includes(l.record.level) && matches(l.record.message, l.record.context)
    );
  });

  const list = new ListControl<Line>({
    lines: () => shown,
    key: (l) => String(l.seq),
    id: (l) => String(l.seq),
    rendered: (index) => view.isDrawn(index),
    reveal: (index) => view.scrollTo(index)
  });
  /** the view is at the newest line, which it then follows */
  let atTop = $state(true);
  // the log keeps hundreds of lines, so the window draws those in view. A line is as tall as its
  // record wraps to, measured as it is drawn. A view reading older lines stays on them as new
  // ones come above
  const view: ListWindow<Line> = new ListWindow(
    () => shown,
    (l) => String(l.seq),
    () => ({
      estimateSize: () => 1.25 * rem.px + 1,
      sizes: `${rem.px} ${settings.density}`,
      overscan: 10,
      anchor: atTop ? undefined : () => true,
      onchange: () => list.scrolled()
    })
  );
  /** the lines a mouse or a pen has come to, which then mount their tooltips */
  const woken = new Woken();
  $effect(() => woken.keep(view.drawn.map((d) => d.key)));
  /**
   * the longest time among the lines shown, which the time column is as wide as: a time has its
   * day before it when it is not today's, and only the lines in view are there to widen it
   */
  const longestTime = $derived.by(() => {
    const now = clock.now;
    const minutes = new Set<string>();
    let longest = "";
    for (const { record } of shown) {
      // the records of one minute are of one day, so their times are as long as each other
      const minute = record.timestamp.slice(0, 16);
      if (minutes.has(minute)) continue;
      minutes.add(minute);
      const time = logTime(record.timestamp, now);
      if (time.length > longest.length) longest = time;
    }
    return longest;
  });
  // the selection counts the rows the filters hide too, as the transfers grid does
  const chosen = $derived(lines.filter((l) => list.selected.has(String(l.seq))));
  const asText = (picked: Line[]) =>
    picked
      .map(
        (l) =>
          `${l.record.timestamp} ${levelLabel(l.record.level)} ${l.record.context}: ${l.record.message}`
      )
      .join("\n");
  const copyChosen = () => void copyText(asText(chosen));
  /** Copies the newest `n` lines the filters show, oldest first, as a log file reads */
  const copyLast = (n: number) => void copyText(asText(shown.slice(0, n).toReversed()));
  let grid = $state<HTMLElement | null>(null);

  /** the lines whose record is cut at six lines, and those shown whole since */
  const cut = new SvelteSet<number>();
  const opened = new SvelteSet<number>();
  // one observer for every record drawn. It answers once the page is laid out, so reading a
  // record's height there lays nothing out again, and it answers again when the record's box
  // changes, which is when its text wraps anew
  const seqOf = new WeakMap<Element, number>();
  const clamped = new ResizeObserver((entries) => {
    for (const { target } of entries) {
      const seq = seqOf.get(target);
      if (seq === undefined) continue;
      if (target.scrollHeight > target.clientHeight) cut.add(seq);
      else cut.delete(seq);
    }
  });
  onDestroy(() => clamped.disconnect());
  const clamp = (seq: number) => (el: HTMLElement) => {
    seqOf.set(el, seq);
    clamped.observe(el);
    return () => {
      clamped.unobserve(el);
      cut.delete(seq);
    };
  };
  /** the levels hidden, then the text */
  const filters = $derived<ActiveFilter[]>([
    ...hidden.map((level) => ({
      id: level,
      label: `${levelLabel(level)} hidden`,
      clear: () => address.filter({ hidden: address.at.hidden.filter((l) => l !== level) })
    })),
    ...typedFilter(typed, () => address.filter({ text: "" }))
  ]);
  /** A level chip pressed: hides or shows its level, or with Alt shows only it */
  const pick = (level: Schemas["LogLevel"], alone: boolean) =>
    address.filter({
      hidden: alone
        ? ALL_LEVELS.filter((l) => l !== level)
        : hidden.includes(level)
          ? hidden.filter((l) => l !== level)
          : [...hidden, level]
    });
  /** how many lines of each level the list holds, for the level chips */
  const counts = $derived(
    lines.reduce<Record<string, number>>((all, l) => {
      all[l.record.level] = (all[l.record.level] ?? 0) + 1;
      return all;
    }, {})
  );
</script>

<Filter.Bar {filters} total={lines.length} noun={LINES}>
  {#snippet text()}
    <Filter.Text
      bind:value={() => address.at.text, (value) => address.filter({ text: value })}
      noun={LINES} />
  {/snippet}
  <Filter.Panel {filters}>
    <Filter.Group label="Levels">
      {#each LEVELS as l (l.level)}
        {const on = $derived(levels.includes(l.level))}
        <Tooltip
          text={
            on ? `Hide ${l.label} lines. Alt-click to show only these` : `Show ${l.label} lines`
          }>
          {#snippet child({ props })}
            <Filter.Chip
              {...props}
              pressed={on}
              hides
              count={counts[l.level] ?? 0}
              class="pr-2 pl-1.5 font-mono text-xs"
              onclick={(e) => pick(l.level, e.altKey)}>
              {l.short}
            </Filter.Chip>
          {/snippet}
        </Tooltip>
      {/each}
    </Filter.Group>
  </Filter.Panel>
  {#snippet actions()}
    {#if paused}
      <Button icon="start" size="sm" onclick={resume}>
        <PlayIcon />Resume{waiting.length ? ` (${formatCount(waiting.length)} new)` : ""}
      </Button>
    {:else}
      <Button icon="start" size="sm" variant="outline" onclick={() => (paused = true)}>
        <PauseIcon />Pause
      </Button>
    {/if}
    {#if chosen.length}
      <Button icon="start" size="sm" variant="outline" onclick={copyChosen}>
        <CopyIcon />Copy {formatCount(chosen.length)}
      </Button>
    {/if}
    <Menu.Root>
      <Menu.Trigger disabled={!shown.length}>
        {#snippet child({ props })}
          <Button icon="both" {...props} size="sm" variant="outline">
            <CopyIcon />Copy last<ChevronDownIcon />
          </Button>
        {/snippet}
      </Menu.Trigger>
      <Menu.Content align="end">
        {#each [50, 100, 500] as n (n)}
          <Menu.Item onSelect={() => copyLast(n)}>{n} lines</Menu.Item>
        {/each}
      </Menu.Content>
    </Menu.Root>
    <Button
      icon="start"
      size="sm"
      variant="outline"
      onclick={() => {
        cleared = [...waiting, ...lines, ...cleared].slice(0, MAX);
        lines = [];
        waiting = [];
        list.clear();
      }}>
      <EraserIcon />Clear
    </Button>
  {/snippet}
</Filter.Bar>

{#if error}<Notice kind="error">{error}</Notice>{/if}

<Filter.Summary
  {filters}
  shown={shown.length}
  total={lines.length}
  noun={LINES}
  refocus={() => grid?.focus()} />

<!-- the rows share one grid's columns, so the time column is as wide as the widest time, which
     has a date before today. Only the lines in view are drawn, in the order they are in, their
     grid placed where the first of them starts -->
<div
  bind:this={grid}
  class="max-h-[65svh] overflow-auto rounded-card border bg-surface font-mono text-xs outline-none [overflow-anchor:none] focus-visible:ring-2 focus-visible:ring-accent"
  role="grid"
  aria-label="Live log"
  aria-multiselectable="true"
  aria-rowcount={shown.length}
  aria-activedescendant={list.activeId}
  tabindex="0"
  onscroll={(e) => (atTop = e.currentTarget.scrollTop === 0)}
  {@attach view.attach}
  {@attach list.attach}
  {@attach freezesWhileUsed(freeze)}>
  {#if shown.length}
    <div class="relative" style:height={`${view.total}px`}>
      <div
        role="rowgroup"
        class="absolute inset-x-0 top-0 grid grid-cols-[auto_2.5rem_minmax(0,1fr)] content-start gap-x-2"
        style:transform={`translateY(${view.drawn[0]?.start ?? 0}px)`}>
        <span class="invisible h-0 overflow-hidden pl-2 whitespace-nowrap" aria-hidden="true">
          {longestTime}
        </span>
        {#each view.drawn as { line: l, key, index } (key)}
          {const level = $derived(LEVEL[l.record.level])}
          {const whole = $derived(opened.has(l.seq))}
          <div
            role="row"
            {...list.line(l, index)}
            aria-rowindex={index + 1}
            data-index={index}
            {@attach view.measure}
            onpointerenter={woken.onenter(key)}
            class={["col-span-3 grid grid-cols-subgrid list-row px-2 row-pad", level.row]}>
            <span role="gridcell" class="whitespace-nowrap text-fg-muted">
              <Time at={l.record.timestamp} as="log" />
            </span>
            <span role="gridcell">{level.short}</span>
            <span role="gridcell" class="flex min-w-0 flex-col items-start">
              <span
                class={["max-w-full wrap-anywhere whitespace-pre-wrap", !whole && "line-clamp-6"]}
                {@attach !whole && clamp(l.seq)}>
                <Tooltip text={l.record.context} dense dormant={woken.dormant(key)}>
                  {#snippet child({ props })}
                    <span {...props} class="text-fg-muted">
                      {l.record.context.split("::").pop()}{l.record.subContext
                        ? `[${l.record.subContext}]`
                        : ""}
                    </span>
                  {/snippet}
                </Tooltip>
                <span dir="auto">{l.record.message}</span>
              </span>
              {#if !whole && cut.has(l.seq)}
                <button
                  type="button"
                  class="font-sans text-accent hover:underline"
                  onclick={() => opened.add(l.seq)}>
                  Show all
                </button>
              {/if}
            </span>
          </div>
        {/each}
      </div>
    </div>
  {:else if lines.length}
    <Filter.Empty {filters} total={lines.length} noun={LINES} refocus={() => grid?.focus()} />
  {:else}
    <EmptyRow text="No log lines" />
  {/if}
</div>
<p class="text-xs text-fg-muted">Keeps the newest {MAX} lines</p>
