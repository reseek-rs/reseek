<script lang="ts">
  import { goto } from "$app/navigation";
  import HashIcon from "@lucide/svelte/icons/hash";
  import MessageSquarePlusIcon from "@lucide/svelte/icons/message-square-plus";
  import SearchIcon from "@lucide/svelte/icons/search";
  import ServerIcon from "@lucide/svelte/icons/server";
  import UsersRoundIcon from "@lucide/svelte/icons/users-round";
  import { type Snippet, untrack } from "svelte";

  import { chatName, isNotices, takesMessages } from "#lib/chat/notices.js";
  import type { Target } from "#lib/chat/pane.svelte.js";
  import { foundHref, resultsHref } from "#lib/chat/route.js";
  import {
    groupHits,
    hitTarget,
    type MessageHit,
    type RoomFound as Room,
    type SearchKind
  } from "#lib/chat/search/match.js";
  import type { ChatSearch } from "#lib/chat/search/search.svelte.js";
  import Button from "#lib/components/ui/Button.svelte";
  import Disclosure from "#lib/components/ui/Disclosure.svelte";
  import EmptyState from "#lib/components/ui/EmptyState.svelte";
  import { FILTERING } from "#lib/components/ui/filter/filter.js";
  import Marked from "#lib/components/ui/Marked.svelte";
  import Notice from "#lib/components/ui/Notice.svelte";
  import PageFooter from "#lib/components/ui/PageFooter.svelte";
  import Select from "#lib/components/ui/Select.svelte";
  import Skeleton from "#lib/components/ui/Skeleton.svelte";
  import Time from "#lib/components/ui/Time.svelte";
  import UserEntry from "#lib/components/users/UserEntry.svelte";
  import Username from "#lib/components/users/Username.svelte";
  import { formatCount, plural } from "#lib/format.js";
  import { ListControl } from "#lib/lists/list.svelte.js";
  import type { Paged } from "#lib/lists/paged.svelte.js";
  import type { Place } from "#lib/lists/pages.js";
  import { session } from "#lib/session.svelte.js";
  import { snippetParts } from "#lib/text.js";
  import type { UserFound as User } from "#lib/users/match.js";

  import RoomFound from "./RoomFound.svelte";

  type Props = {
    /** the rooms and users found for `q`, kept while the chat screen is open */
    search: ChatSearch;
    /** the messages found for `q`, a page at a time, kept with them */
    hits: Paged<MessageHit, { q: string; kind: SearchKind }>;
    q: string;
    /** the messages searched, from the address */
    kind: SearchKind;
    /** shown before the title, such as the button that opens the chat list on a narrow screen */
    lead: Snippet;
    onjoin: (name: string) => void;
    onnew: (username: string) => void;
  };

  let { search, hits, q, kind, lead, onjoin, onnew }: Props = $props();

  type Line =
    | { kind: "chat"; key: string; target: Target }
    | { kind: "room"; key: string; room: Room }
    | { kind: "user"; key: string; user: User }
    | { kind: "hit"; key: string; hit: MessageHit };

  $effect(() => {
    if (!search.current) void search.read();
  });

  const rooms = $derived(
    search.found.rooms.map((room): Line => ({ kind: "room", key: `room:${room.name}`, room }))
  );
  const users = $derived(
    search.found.users.map((user): Line => ({ kind: "user", key: `user:${user.name}`, user }))
  );
  /** the messages held are this search's, and were read */
  const held = $derived(hits.current && !hits.error);
  const messages = $derived(
    groupHits(held ? hits.items : []).flatMap(({ key, target, hits }): Line[] => [
      { kind: "chat", key: `chat:${key}`, target },
      ...hits.map((hit): Line => ({ kind: "hit", key: `hit:${key}:${hit.localId}`, hit }))
    ])
  );

  const open = (line: Line) => {
    search.line = line.key;
    const place = { page: hits.page, size: hits.size };
    if (line.kind === "room") {
      void goto(foundHref({ kind: "room", name: line.room.name }, q, kind, undefined, place));
    } else if (line.kind === "user") {
      void goto(foundHref({ kind: "user", name: line.user.name }, q, kind, undefined, place));
    } else if (line.kind === "hit") {
      void goto(foundHref(hitTarget(line.hit), q, kind, line.hit.localId, place));
    }
  };

  // each part is a grid of its own, so a part folded leaves the others whole
  const part = (lines: () => Line[]) => {
    const list = new ListControl<Line>({
      lines,
      key: (l) => l.key,
      id: (l) => (l.kind === "chat" ? null : l.key),
      onopen: open,
      openOnClick: true
    });
    if (lines().some((l) => l.key === search.line)) list.focusedKey = search.line;
    return list;
  };
  const roomList = part(() => rooms);
  const userList = part(() => users);
  const hitList = part(() => messages);

  /**
   * The part that takes the keys on arrival from the box or a chat: the one holding the line last
   * opened, else the first one shown
   */
  const arrival = () => {
    const shown = [
      ...(search.open.rooms ? [roomList] : []),
      ...(search.open.users ? [userList] : []),
      hitList
    ].filter((l) => l.lines.length);
    return shown.find((l) => l.focusedKey !== null && l.focusIndex !== -1) ?? shown[0];
  };

  let scroller = $state<HTMLElement | null>(null);
  /** Puts the view back where it was and gives the keys to a part, on arrival */
  const arrive = (node: HTMLElement) => {
    // once per mount. a fold or a late answer later must leave focus where the user put it
    untrack(() => {
      node.scrollTop = search.scrollTop;
      arrival()?.focus();
    });
  };

  /** Shows another page of messages from the top of the results */
  const goPlace = (next: Place) => {
    hits.go(next);
    search.scrollTop = 0;
    search.line = null;
    scroller?.scrollTo({ top: 0 });
  };

  const write = $derived(session.can("ReadWrite"));
  const total = $derived(held ? hits.total : 0);
  const empty = $derived(!rooms.length && !users.length && !total && !hits.error);
  const row = "flex items-center gap-2 pick-row px-2 py-1.5";
  const MATCHES = ["match", "matches"] as const;
</script>

{#snippet grid(list: ListControl<Line>, label: string)}
  <div
    class="rounded-control outline-none focus-visible:ring-2 focus-visible:ring-accent"
    role="grid"
    aria-label={label}
    aria-activedescendant={list.activeId}
    tabindex="0"
    {@attach list.attach}>
    {#each list.lines as line, i (line.key)}
      {#if line.kind === "chat"}
        <div
          role="row"
          {...list.line(line, i)}
          class="flex items-center gap-1.5 px-2 pt-2 text-xs font-medium text-fg-muted">
          <span role="gridcell" class="flex min-w-0 items-center gap-1.5">
            {#if line.target.kind === "room"}
              <HashIcon class="size-3.5 shrink-0" /><span class="truncate">
                {line.target.name}
              </span>
            {:else if isNotices(line.target)}
              <ServerIcon class="size-3.5 shrink-0" /><span class="truncate">
                {chatName(line.target)}
              </span>
            {:else}
              <Username name={line.target.name} />
            {/if}
          </span>
        </div>
      {:else if line.kind === "room"}
        <div role="row" {...list.line(line, i)} class={row}>
          <span role="gridcell" class="flex min-w-0 flex-1 items-center gap-2">
            <RoomFound room={line.room} text={q} />
          </span>
        </div>
      {:else if line.kind === "user"}
        <div role="row" {...list.line(line, i)} class={row}>
          <span role="gridcell" class="flex min-w-0 flex-1 items-center gap-2">
            <UserEntry user={line.user} text={q} />
          </span>
        </div>
      {:else}
        {const hit = $derived(line.hit)}
        <div role="row" {...list.line(line, i)} class={[row, "flex-wrap items-baseline"]}>
          <span role="gridcell" class="flex min-w-0 flex-1 flex-wrap items-baseline gap-x-2">
            <time class="text-xs text-fg-muted" datetime={hit.timestamp}>
              <Time at={hit.timestamp} as="full" />
            </time>
            {#if hit.room}<Username name={hit.username} class="text-xs" />{/if}
            <span class="min-w-0 flex-1 basis-48 text-sm wrap-anywhere" dir="auto">
              <Marked parts={snippetParts(hit.snippet)} />
            </span>
          </span>
        </div>
      {/if}
    {/each}
  </div>
{/snippet}

{#snippet heading(title: string, count: number)}
  <span class="font-medium">{title}</span>
  <span class="text-fg-muted tabular-nums">{formatCount(count)}</span>
{/snippet}

<div class="flex min-h-0 flex-1 flex-col">
  <header class="flex flex-wrap items-center gap-x-2 gap-y-1 border-b px-3 py-2">
    {@render lead()}
    <h2 class="min-w-0 flex-1 basis-40 truncate font-medium">
      {q ? `Results for "${q}"` : "Search"}
    </h2>
    {#if q}
      <Select
        class={["w-44", kind !== "all" && FILTERING]}
        aria-label="Which messages"
        bind:value={
          () => kind,
          (next) => void goto(resultsHref(q, next, { page: 1, size: hits.size }), { replace: true })
        }
        options={[
          { value: "all" as SearchKind, label: "All messages" },
          { value: "private" as SearchKind, label: "Private messages" },
          { value: "rooms" as SearchKind, label: "Room messages" }
        ]} />
    {/if}
  </header>
  {#if hits.current && hits.error}<Notice kind="error">{hits.error}</Notice>{/if}
  {#if !q}
    <EmptyState
      icon={SearchIcon}
      title="Search rooms, users and messages"
      description={
        'Use the box above the chat list. Messages match a "quoted phrase" or one word OR another.'
      } />
  {:else if !search.current || !hits.current}
    <div class="flex flex-col gap-3 p-3" aria-hidden="true">
      {#each [0, 1, 2] as n (n)}<Skeleton class="h-9 w-full" />{/each}
    </div>
  {:else if empty}
    <EmptyState icon={SearchIcon} title={`Nothing matches "${q}"`}>
      {#snippet action()}
        {#if write}
          <div class="flex flex-wrap justify-center gap-1">
            {#if takesMessages(q)}
              <Button icon="start" variant="outline" size="sm" onclick={() => onnew(q)}>
                <MessageSquarePlusIcon />Message {q}
              </Button>
            {/if}
            <Button icon="start" variant="outline" size="sm" onclick={() => onjoin(q)}>
              <UsersRoundIcon />Join {q}
            </Button>
          </div>
        {/if}
      {/snippet}
    </EmptyState>
  {:else}
    <div
      bind:this={scroller}
      class="flex min-h-0 flex-1 flex-col gap-1 overflow-y-auto p-2"
      role="region"
      aria-label="Search results"
      onscroll={(e) => (search.scrollTop = e.currentTarget.scrollTop)}
      {@attach arrive}>
      {#if rooms.length}
        <Disclosure bind:open={search.open.rooms} level={3} trigger="gap-2 px-2 pt-2 pb-1">
          {#snippet label()}{@render heading("Rooms", rooms.length)}{/snippet}
          {@render grid(roomList, "Rooms")}
        </Disclosure>
      {/if}
      {#if users.length}
        <Disclosure bind:open={search.open.users} level={3} trigger="gap-2 px-2 pt-2 pb-1">
          {#snippet label()}{@render heading("Users", users.length)}{/snippet}
          {@render grid(userList, "Users")}
        </Disclosure>
      {/if}
      {#if total}
        <h3 class="flex gap-2 px-2 pt-2 pb-1 text-sm">
          <span class="font-medium">Messages</span>
          <span class="text-fg-muted">{plural(total, ...MATCHES)}</span>
        </h3>
        {@render grid(hitList, "Messages")}
        <div class="px-2 pt-2">
          <PageFooter
            place={{ page: hits.page, size: hits.size }}
            {total}
            noun={MATCHES}
            onplace={goPlace} />
        </div>
      {/if}
    </div>
  {/if}
</div>
