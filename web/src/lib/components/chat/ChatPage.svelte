<script lang="ts">
  import { afterNavigate, goto } from "$app/navigation";
  import ArrowLeftIcon from "@lucide/svelte/icons/arrow-left";
  import BellOffIcon from "@lucide/svelte/icons/bell-off";
  import BellRingIcon from "@lucide/svelte/icons/bell-ring";
  import MessagesSquareIcon from "@lucide/svelte/icons/messages-square";
  import PanelLeftIcon from "@lucide/svelte/icons/panel-left";
  import { Dialog } from "bits-ui";

  import { paneKey } from "#lib/chat/chat.svelte.js";
  import { columns } from "#lib/chat/columns.svelte.js";
  import { chatName } from "#lib/chat/notices.js";
  import { chatWantsDesktop, notifier, notifyOptions } from "#lib/chat/notify.svelte.js";
  import type { Target } from "#lib/chat/pane.svelte.js";
  import { chatLayout } from "#lib/chat/prefs.svelte.js";
  import { chatOrder } from "#lib/chat/rooms/order.js";
  import { foundHref, resultsHref } from "#lib/chat/route.js";
  import type { MessageHit, SearchKind } from "#lib/chat/search/match.js";
  import { ChatSearch, readHits } from "#lib/chat/search/search.svelte.js";
  import JoinRoomDialog from "#lib/components/chat/rooms/JoinRoomDialog.svelte";
  import PublicFeed from "#lib/components/chat/rooms/PublicFeed.svelte";
  import Button from "#lib/components/ui/Button.svelte";
  import EmptyState from "#lib/components/ui/EmptyState.svelte";
  import ResizeHandle from "#lib/components/ui/ResizeHandle.svelte";
  import Scrim from "#lib/components/ui/Scrim.svelte";
  import Tooltip from "#lib/components/ui/Tooltip.svelte";
  import { Paged } from "#lib/lists/paged.svelte.js";
  import type { Place } from "#lib/lists/pages.js";
  import { chatHref, roomHref } from "#lib/nav.js";
  import { useCrumbs } from "#lib/shell/crumbs.svelte.js";
  import { CHAT } from "#lib/ui/bindings.js";
  import { isPressed, keyStep, layerOpen } from "#lib/ui/keys.js";
  import { viewport } from "#lib/ui/viewport.svelte.js";
  import { DESKTOP_NEEDS_HTTPS, TURN_ON_NOTIFICATIONS } from "#lib/wording.js";

  import ChatList from "./ChatList.svelte";
  import NewMessageDialog from "./NewMessageDialog.svelte";
  import Pane from "./Pane.svelte";
  import SearchResults from "./search/SearchResults.svelte";

  type Props = {
    /** the pane to show, "search" for the search results, "public" for the public room feed,
     * null for none */
    target: Target | "search" | "public" | null;
    /** a message to open the pane at */
    at: number | null;
    /** the search, on its results and on a chat opened from them */
    q: string;
    /** the messages the search looks at */
    kind: SearchKind;
    /** the page of the messages found, on the results and on a chat opened from them */
    place: Place;
  };

  let { target, at, q, kind, place }: Props = $props();

  $effect(() => {
    columns.listShown = viewport.lg;
  });
  let sheet = $state(false);
  let joining = $state(false);
  let joinName = $state("");
  let writing = $state(false);
  let writeTo = $state("");

  /** the chat on show, if one is */
  const opened = $derived(target && target !== "search" && target !== "public" ? target : null);
  /** kept while the screen is open, so coming back from a chat finds the results as they were */
  const results = new ChatSearch(() => q);
  /** the messages found, a page at a time, kept like the names */
  const hits = new Paged({
    key: (hit: MessageHit) => `${hit.kind}:${hit.localId}`,
    query: () => ({ q, kind }),
    place: () => place,
    // a chat opened from the results keeps its own address and carries the place for the way back
    onplace: (next) =>
      void goto(
        opened ? foundHref(opened, q, kind, at ?? undefined, next) : resultsHref(q, kind, next),
        { replace: true, reset: false }
      ),
    read: (search, { offset, limit }) => readHits(search.q, search.kind, offset, limit)
  });
  const fromResults = $derived(!!q && !!opened);
  // the results wait only while the search is what is being followed
  $effect(() => {
    if (!q) results.forget();
  });

  const current = $derived(opened && paneKey(opened.kind, opened.name));
  const wantsDesktop = $derived(chatWantsDesktop(notifyOptions()));
  const asking = $derived(notifier.permission === "default" && wantsDesktop);
  const insecure = $derived(notifier.permission === "insecure" && wantsDesktop);

  // the breadcrumb names the chat on show
  useCrumbs(() => {
    if (target === "search") return [{ label: "Search results" }];
    if (target === "public") return [{ label: "All public rooms" }];
    if (!target) return [];
    return [{ label: target.kind === "room" ? `#${target.name}` : chatName(target) }];
  });

  // a narrow screen shows the list in a sheet, which going to a chat closes
  afterNavigate(() => (sheet = false));

  const onjoin = (name = "") => {
    joinName = name;
    joining = true;
  };
  const onnew = (name = "") => {
    writeTo = name;
    writing = true;
  };

  // focus stays where it was, so the keys go on working
  const go = (t: Target) =>
    void goto(t.kind === "user" ? chatHref(t.name) : roomHref(t.name), { reset: false });

  // the chat opened from the results gives way to them, so Back passes over neither twice
  const backToResults = () => void goto(resultsHref(q, kind, place), { replace: true });

  // Alt+Up and Alt+Down move to the chat above or below; Escape goes back to the search results
  // a chat was opened from, once nothing open takes it. A key the focused element handled, as a
  // username takes Alt+Down for its card, is left to it
  const keydown = (e: KeyboardEvent) => {
    if (e.defaultPrevented) return;
    if (isPressed(CHAT.backToResults, e) && fromResults && !layerOpen()) {
      backToResults();
      return;
    }
    const way = keyStep(CHAT.next, e);
    if (way) {
      // from the chats themselves, so it works with the list closed in its sheet
      const order = chatOrder();
      const at = order.findIndex((t) => paneKey(t.kind, t.name) === current);
      const next = order[at + way] ?? (at === -1 ? order[0] : undefined);
      if (!next) return;
      e.preventDefault();
      go(next);
    }
  };
</script>

<svelte:window onkeydown={keydown} />

{#snippet list()}
  <ChatList {current} feed={target === "public"} {q} {kind} {onjoin} {onnew} />
{/snippet}

{#snippet lead()}
  {#if !viewport.lg}
    <Tooltip text="Chats">
      {#snippet child({ props })}
        <Button
          {...props}
          variant="ghost"
          size="icon-sm"
          aria-label="Chats"
          onclick={() => (sheet = true)}>
          <PanelLeftIcon />
        </Button>
      {/snippet}
    </Tooltip>
  {/if}
{/snippet}

<!-- the whole content area, edge to edge, as a desktop chat app: the list, the conversation and
     its side panel are columns divided by borders -->
<div
  class="flex h-(--content-h) overflow-hidden bg-surface"
  data-chat
  bind:clientWidth={columns.total}>
  {#if viewport.lg}
    {const { width, min, max, initial } = $derived(columns.listColumn)}
    <div class="relative flex shrink-0 flex-col border-r" style:width={`${width}px`}>
      {@render list()}
      <ResizeHandle
        bind:value={() => width, (w) => (columns.list = w)}
        {min}
        {max}
        {initial}
        edge="right"
        label="Chat list width"
        onchange={(w) => (chatLayout.listWidth = w)}
        class="absolute inset-y-0 -right-1 z-10 w-2" />
    </div>
  {/if}
  <div class="flex min-w-0 flex-1 flex-col">
    {#if asking}
      <!-- the text keeps the line's width and the button goes under it when both don't fit -->
      <div
        class="flex flex-wrap items-center gap-x-2 gap-y-1 border-b px-3 py-1.5 text-xs text-fg-muted">
        <span class="flex min-w-[min(100%,16rem)] flex-1 items-center gap-2">
          <BellRingIcon class="size-3.5 shrink-0" />Get a desktop notification for new messages
          while this tab is in the background
        </span>
        <Button variant="link" class="text-xs" onclick={() => void notifier.ask()}>
          {TURN_ON_NOTIFICATIONS}
        </Button>
      </div>
    {/if}
    {#if insecure}
      <p class="flex items-center gap-2 border-b px-3 py-1.5 text-xs text-fg-muted">
        <BellOffIcon class="size-3.5 shrink-0" />{DESKTOP_NEEDS_HTTPS}
      </p>
    {/if}
    {#if target === "search"}
      {#key q}
        <SearchResults search={results} {hits} {q} {kind} {lead} {onjoin} {onnew} />
      {/key}
    {:else if target === "public"}
      <PublicFeed {lead} />
    {:else if target}
      {#if fromResults}
        <button
          type="button"
          class="flex min-w-0 items-center gap-1.5 border-b px-3 py-1.5 text-left text-xs text-fg-muted hover:text-fg"
          onclick={backToResults}>
          <ArrowLeftIcon class="size-3.5 shrink-0" />
          <span class="truncate">Back to results for "{q}"</span>
        </button>
      {/if}
      {#key `${current} ${at}`}
        <Pane {target} {at} {lead} />
      {/key}
    {:else if viewport.lg}
      <EmptyState icon={MessagesSquareIcon} title="No chat selected" />
    {:else}
      {@render list()}
    {/if}
  </div>
</div>

{#if !viewport.lg}
  <Dialog.Root bind:open={sheet}>
    <Dialog.Portal>
      <Scrim />
      <Dialog.Content
        class="fixed inset-y-0 left-0 z-50 box-content flex w-80 max-w-[90vw] flex-col bg-surface safe-t safe-b safe-l shadow-raised data-[state=closed]:animate-sheet-out data-[state=open]:animate-sheet-in">
        <Dialog.Title class="sr-only">Chats</Dialog.Title>
        {@render list()}
      </Dialog.Content>
    </Dialog.Portal>
  </Dialog.Root>
{/if}

<JoinRoomDialog bind:open={joining} name={joinName} />
<NewMessageDialog bind:open={writing} username={writeTo} />
