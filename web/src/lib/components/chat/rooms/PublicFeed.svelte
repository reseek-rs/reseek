<script lang="ts">
  import ArrowDownIcon from "@lucide/svelte/icons/arrow-down";
  import RadioTowerIcon from "@lucide/svelte/icons/radio-tower";
  import SearchIcon from "@lucide/svelte/icons/search";
  import type { Snippet } from "svelte";
  import { tick } from "svelte";

  import { app } from "#lib/app.svelte.js";
  import { actionOf } from "#lib/chat/messages/rich.js";
  import { feedMatches, PublicFeed } from "#lib/chat/rooms/feed.svelte.js";
  import LongText from "#lib/components/chat/messages/LongText.svelte";
  import Button from "#lib/components/ui/Button.svelte";
  import EmptyState from "#lib/components/ui/EmptyState.svelte";
  import Input from "#lib/components/ui/Input.svelte";
  import Tooltip from "#lib/components/ui/Tooltip.svelte";
  import Username from "#lib/components/users/Username.svelte";
  import { formatCount, formatDate, shortTime } from "#lib/format.js";
  import { Freeze, heldBy } from "#lib/lists/interaction.svelte.js";
  import { roomHref } from "#lib/nav.js";

  /** the button that shows the chat list on a narrow screen */
  let { lead }: { lead?: Snippet } = $props();

  /** how close to the bottom the view counts as there, in pixels */
  const NEAR = 48;

  const feed = new PublicFeed();
  $effect(() => {
    feed.open();
    return () => feed.close();
  });

  let filter = $state("");
  const words = $derived(filter.toLowerCase().split(/\s+/).filter(Boolean));
  const shown = $derived(
    words.length ? feed.lines.filter((line) => feedMatches(line, words)) : feed.lines
  );
  const connected = $derived(app.isServerConnected);

  let box = $state<HTMLElement | null>(null);
  /** held while a name's card or menu in the feed is open */
  const freeze = new Freeze();
  let atBottom = $state(true);
  /** messages shown since the view left the bottom */
  let fresh = $state(0);

  const seen = () => {
    if (box) atBottom = box.scrollHeight - box.scrollTop - box.clientHeight < NEAR;
    if (atBottom) fresh = 0;
  };
  const toBottom = () => {
    if (box) box.scrollTop = box.scrollHeight;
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
      <span class="text-xs text-fg-muted"><span>Live and not saved</span></span>
    </div>
    <Input
      type="search"
      icon={SearchIcon}
      bind:value={filter}
      placeholder="Filter by room, name or text"
      aria-label="Filter messages"
      wrapperClass="w-full sm:w-64" />
  </header>
  <div class="relative flex min-h-0 flex-1 flex-col">
    {#if !shown.length}
      {#if !connected}
        <EmptyState icon={RadioTowerIcon} title="Not connected to the Soulseek server" />
      {:else if feed.lines.length}
        <EmptyState icon={SearchIcon} title="No messages match" />
      {:else}
        <EmptyState icon={RadioTowerIcon} title="Waiting for messages" />
      {/if}
    {:else}
      <!-- a log takes focus, so the keys scroll it -->
      <!-- svelte-ignore a11y_no_noninteractive_tabindex -->
      <div
        bind:this={box}
        class="min-h-0 flex-1 overflow-y-auto py-2 outline-none focus-visible:ring-2 focus-visible:ring-accent focus-visible:ring-inset"
        role="log"
        tabindex="0"
        aria-live="off"
        aria-label="Messages in public rooms"
        onscroll={seen}
        {@attach heldBy(freeze)}>
        {#each shown as line (line.id)}
          {const action = $derived(actionOf(line.message))}
          <div class="flex items-baseline gap-2 px-3 py-0.5 text-sm leading-5">
            <Tooltip text={formatDate(line.receivedAt)} dense>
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
