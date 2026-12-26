<script lang="ts">
  import ArrowDownIcon from "@lucide/svelte/icons/arrow-down";
  import RadioTowerIcon from "@lucide/svelte/icons/radio-tower";
  import type { Snippet } from "svelte";
  import { tick } from "svelte";

  import { app } from "#lib/app.svelte.js";
  import { actionOf } from "#lib/chat/messages/rich.js";
  import { FEED_LINES, PublicFeed } from "#lib/chat/rooms/feed.svelte.js";
  import LongText from "#lib/components/chat/messages/LongText.svelte";
  import Button from "#lib/components/ui/Button.svelte";
  import EmptyState from "#lib/components/ui/EmptyState.svelte";
  import * as Filter from "#lib/components/ui/filter/filter.js";
  import Tooltip from "#lib/components/ui/Tooltip.svelte";
  import Username from "#lib/components/users/Username.svelte";
  import { formatCount, formatDate, shortTime, exactTime } from "#lib/format.js";
  import { typedFilter } from "#lib/lists/filtered.js";
  import { Freeze, heldBy } from "#lib/lists/interaction.svelte.js";
  import { matcher } from "#lib/lists/match.js";
  import { ListWindow } from "#lib/lists/virtual.svelte.js";
  import { Woken } from "#lib/lists/wake.js";
  import { roomHref } from "#lib/nav.js";
  import { rem } from "#lib/ui/viewport.svelte.js";

  /** the button that shows the chat list on a narrow screen */
  let { lead }: { lead?: Snippet } = $props();

  /** how close to the bottom the view counts as there, in pixels */
  const NEAR = 48;

  const feed = new PublicFeed();
  $effect(() => {
    feed.open();
    return () => feed.close();
  });

  const MESSAGES = ["message", "messages"] as const;
  let filter = $state("");
  let filterBox = $state<HTMLInputElement | null>(null);
  const filters = $derived(typedFilter(filter, () => (filter = "")));
  const shown = $derived.by(() => {
    if (!filter) return feed.lines;
    const matches = matcher(filter);
    return feed.lines.filter((line) => matches(line.roomName, line.username, line.message));
  });
  const connected = $derived(app.isServerConnected);

  let box = $state<HTMLElement | null>(null);
  /** held while a name's card or menu in the feed is open */
  const freeze = new Freeze();
  // the feed keeps hundreds of lines, so the window draws those in view. A line is as tall as
  // its text wraps to, measured as it is drawn. A view reading older lines stays on them as the
  // oldest go
  const view = new ListWindow(
    () => shown,
    (line) => String(line.id),
    () => ({
      estimateSize: () => 1.5 * rem.px,
      sizes: rem.px,
      overscan: 12,
      paddingStart: 0.5 * rem.px,
      paddingEnd: 0.5 * rem.px,
      anchorTo: "end",
      scrollEndThreshold: NEAR
    })
  );
  /** the lines a mouse or a pen has come to, which then mount their tooltips */
  const woken = new Woken();
  $effect(() => woken.keep(view.drawn.map((d) => d.key)));
  let atBottom = $state(true);
  /** messages shown since the view left the bottom */
  let fresh = $state(0);

  const seen = () => {
    if (box) atBottom = box.scrollHeight - box.scrollTop - box.clientHeight < NEAR;
    if (atBottom) fresh = 0;
  };
  const toBottom = () => {
    view.scrollToEnd();
    fresh = 0;
  };

  // the newest line counted, and the last line shown; a view at the bottom follows a change of
  // either unless the list is held, as by an open card, and otherwise the button counts the new
  // lines the filter shows
  let counted = 0;
  let last = 0;
  $effect(() => {
    const newest = feed.lines.at(-1)?.id ?? 0;
    let added = 0;
    for (let i = shown.length - 1; i >= 0 && shown[i].id > counted; i -= 1) added += 1;
    counted = newest;
    const end = shown.at(-1)?.id ?? 0;
    if (end === last) return;
    last = end;
    if (atBottom && !freeze.frozen) void tick().then(toBottom);
    else fresh += added;
  });
</script>

<section class="flex min-h-0 min-w-0 flex-1 flex-col" aria-label="All public rooms">
  <header class="flex min-h-12 flex-wrap items-center gap-x-2 gap-y-1 border-b px-3 py-2">
    {@render lead?.()}
    <RadioTowerIcon class="size-4 shrink-0 text-fg-muted" />
    <div class="name-count min-w-0 flex-1 gap-2">
      <h2 class="truncate font-medium">All public rooms</h2>
      <span class="text-xs text-fg-muted">
        <span>Live, last {formatCount(FEED_LINES)} messages, not saved</span>
      </span>
    </div>
    <Filter.Text bind:value={filter} noun={MESSAGES} bind:ref={filterBox} class="w-full sm:w-64" />
  </header>
  <div class="relative flex min-h-0 flex-1 flex-col">
    {#if !shown.length}
      {#if !connected}
        <EmptyState icon={RadioTowerIcon} title="Not connected to the Soulseek server" />
      {:else if filters.length && feed.lines.length}
        <Filter.Empty
          {filters}
          total={feed.lines.length}
          noun={MESSAGES}
          refocus={() => filterBox?.focus()} />
      {:else}
        <EmptyState icon={RadioTowerIcon} title="Waiting for messages" />
      {/if}
    {:else}
      <!-- a log takes focus, so the keys scroll it -->
      <!-- svelte-ignore a11y_no_noninteractive_tabindex -->
      <div
        bind:this={box}
        class="min-h-0 flex-1 overflow-y-auto outline-none [overflow-anchor:none] focus-visible:ring-2 focus-visible:ring-accent focus-visible:ring-inset"
        role="log"
        tabindex="0"
        aria-live="off"
        aria-label="Messages in public rooms"
        onscroll={seen}
        {@attach view.attach}
        {@attach heldBy(freeze)}>
        <div class="relative" style:height={`${view.total}px`}>
          {#each view.drawn as { line, key, index, start } (key)}
            {const action = $derived(actionOf(line.message))}
            <!-- the pointer only wakes the line's tooltip, which the line does nothing with -->
            <!-- svelte-ignore a11y_no_static_element_interactions -->
            <div
              class="absolute inset-x-0 top-0 flex items-baseline gap-2 px-3 py-0.5 text-sm leading-5"
              style:transform={`translateY(${start}px)`}
              data-index={index}
              onpointerenter={woken.onenter(key)}
              {@attach view.measure}>
              <Tooltip text={exactTime(line.receivedAt)} dense dormant={woken.dormant(key)}>
                {#snippet child({ props })}
                  <time
                    {...props}
                    class="shrink-0 text-xs text-fg-muted tabular-nums"
                    datetime={line.receivedAt}>
                    {shortTime(line.receivedAt)}
                  </time>
                {/snippet}
              </Tooltip>
              <p class="min-w-0 wrap-anywhere">
                <a
                  href={roomHref(line.roomName)}
                  class="font-medium text-fg-muted underline-offset-2 hover:text-fg hover:underline">
                  #{line.roomName}
                </a>
                <Username name={line.username} card class="ml-1" />
                <span
                  class={["ml-1 whitespace-pre-wrap", action && "text-fg-muted italic"]}
                  dir="auto">
                  <LongText text={action ?? line.message} watch={[]} />
                </span>
              </p>
            </div>
          {/each}
        </div>
      </div>
      {#if !atBottom}
        <Button
          icon="start"
          size="sm"
          variant="secondary"
          class="absolute bottom-3 left-1/2 -translate-x-1/2 shadow-raised"
          onclick={toBottom}>
          <ArrowDownIcon />{fresh ? `${formatCount(fresh)} new` : "Jump to latest"}
        </Button>
      {/if}
    {/if}
  </div>
</section>
