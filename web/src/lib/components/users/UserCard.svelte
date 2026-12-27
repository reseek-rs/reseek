<script lang="ts">
  import EllipsisIcon from "@lucide/svelte/icons/ellipsis";
  import type { Snippet } from "svelte";

  import { app } from "#lib/app.svelte.js";
  import Badge from "#lib/components/ui/Badge.svelte";
  import Button from "#lib/components/ui/Button.svelte";
  import Flag from "#lib/components/ui/Flag.svelte";
  import * as Menu from "#lib/components/ui/menu/menu.js";
  import Skeleton from "#lib/components/ui/Skeleton.svelte";
  import Time from "#lib/components/ui/Time.svelte";
  import Tooltip from "#lib/components/ui/Tooltip.svelte";
  import { formatCount, formatSpeed, plural } from "#lib/format.js";
  import { userHref } from "#lib/nav.js";
  import { clock } from "#lib/ui/clock.svelte.js";
  import { DOTS } from "#lib/ui/dots.js";
  import { canManage, profileOf, reach } from "#lib/users/actions.js";
  import { blockEnd } from "#lib/users/block.svelte.js";
  import { BUDDIES, buddyBadge, PRIVILEGED, queueOf } from "#lib/users/groups.js";
  import { firstLines, ownProfile, pictureOf, SHARES_UNKNOWN } from "#lib/users/profile.svelte.js";
  import type { UserSummary } from "#lib/users/users.svelte.js";
  import { BUDDY } from "#lib/wording.js";

  import Avatar from "./Avatar.svelte";
  import GroupBadge from "./GroupBadge.svelte";
  import NotesEditor from "./profile/NotesEditor.svelte";
  import Username from "./Username.svelte";

  type Props = {
    name: string;
    /** what the directory holds, undefined until it arrived */
    user: UserSummary | undefined;
    /** the items of the card's More menu, the actions beside its two buttons */
    menu?: Snippet;
    /** the menu opened or closed */
    onmenuchange?: (open: boolean) => void;
    /** the pointer entered or left the menu, which renders outside the card */
    onmenupointer?: (inside: boolean) => void;
    /** the open menu's element */
    menuBox?: HTMLElement | null;
    /** a profile not saved yet, which the card shows as it would show for us */
    draft?: { description: string; src: string | null; pictureUrl: string | null };
  };

  let {
    name,
    user,
    menu,
    onmenuchange,
    onmenupointer,
    menuBox = $bindable(null),
    draft
  }: Props = $props();

  /**
   * our whole note on them, once read, where this session may write one: the summary holds its
   * first lines only, which an edit would otherwise save over the rest
   */
  let notes = $state<string | null>(null);
  // a value of its own, so the state document arriving again reads the note once, not each time
  const writable = $derived(!draft && canManage(name));
  $effect(() => {
    notes = null;
    if (!writable) return;
    let current = true;
    void profileOf(name, false).then((profile) => {
      // a profile that cannot be read leaves the summary's lines, read-only
      if (current && profile.ok) notes = profile.data.notes;
    });
    return () => {
      current = false;
    };
  });

  // our own name shows what peers are sent now, from our profile
  const own = $derived(!!app.state?.user.username && app.state.user.username === name);
  // our own presence and share counts come from the daemon's state, which the directory has no
  // row for
  const presence = $derived.by(() => {
    const p = own ? (app.state?.server.isLoggedIn ? "Online" : "Offline") : user?.presence;
    if (!p) return { dot: "bg-fg-subtle/40", text: "Unknown" };
    if (p === "Online") return { dot: DOTS.success, text: "Online" };
    if (p === "Away") {
      return {
        dot: DOTS.warning,
        text: user?.presenceAt ? "Away since" : "Away",
        at: user?.presenceAt,
        as: "chat" as const
      };
    }
    return {
      dot: "bg-fg-subtle",
      text: user?.presenceAt ? "Offline, last online" : "Offline",
      at: user?.presenceAt,
      as: "ago" as const
    };
  });
  const stats = $derived(
    own && app.state
      ? { ...app.state.user.statistics, fetchedAt: null }
      : (user?.statistics ?? null)
  );
  const figures = $derived(user?.figures);
  /** the groups beside the queue's, but those the badges before them already say */
  const queue = $derived(user ? queueOf(user) : null);
  const others = $derived.by(() => {
    const said = [user?.uploads.queue, PRIVILEGED, BUDDIES];
    return user?.groups.filter((g) => !said.includes(g.name)) ?? [];
  });
  $effect(() => {
    if (own) ownProfile.need();
  });
  const pictureUrl = $derived(draft ? draft.pictureUrl : pictureOf(name, user));
  // the draft is a new object on each change in the editor, its picture's too, so its text is
  // read out on its own and cut only when it changes
  const ownText = $derived(draft ? draft.description : own ? ownProfile.data?.description : null);
  const description = $derived(
    ownText === null || ownText === undefined ? user?.description : firstLines(ownText, 3) || null
  );
  const actions = $derived(reach(name, { only: ["message", "shares"] }));
</script>

<div class="flex flex-col gap-3 text-sm">
  <div class="flex items-center gap-3">
    <!-- the face and the name go to the profile; a draft is our own profile being edited, which a
         link would leave -->
    <Avatar {name} {pictureUrl} src={draft?.src} link={!draft} class="size-12" />
    <div class="flex min-w-0 flex-col">
      {#if draft}
        <Username plain {name} wrap />
      {:else}
        <a href={userHref(name)} class="group" aria-label={name}>
          <Username plain {name} wrap class="underline-offset-2 group-hover:underline" />
        </a>
      {/if}
      <span class="flex items-center gap-1.5 text-xs text-fg-muted">
        <span class={["size-2 rounded-full", presence.dot]}></span>
        {presence.text}
        {#if presence.at}<Time at={presence.at} as={presence.as} />{/if}
        <Flag code={user?.countryCode} />
      </span>
    </div>
  </div>

  {#if description}
    <p class="line-clamp-3 text-xs wrap-anywhere whitespace-pre-line text-fg">{description}</p>
  {/if}

  {#if !user && !own}
    <Skeleton class="h-4 w-3/4" />
    <Skeleton class="h-4 w-1/2" />
  {:else}
    {#if user}
      <div class="flex flex-wrap gap-1">
        {#if queue}<GroupBadge group={queue} queue />{/if}
        {#if user.block}
          {const block = $derived(user.block)}
          <Tooltip
            text={
              [block.reason, blockEnd(block, clock.now)].filter(Boolean).join(", ") || undefined
            }
            spoken>
            {#snippet child({ props })}
              <Badge {...props} tone="danger">blocked</Badge>
            {/snippet}
          </Tooltip>
        {/if}
        {#if user.isPrivileged}<Badge tone="warning">privileged</Badge>{/if}
        {#if buddyBadge(user)}<Badge tone="info">{BUDDY.badge}</Badge>{/if}
        {#each others.slice(0, 3) as group (group.name)}
          <GroupBadge {group} />
        {/each}
        {#if others.length > 3}<Badge tone="outline">+{others.length - 3}</Badge>{/if}
      </div>
    {/if}

    <p class="text-xs">
      {#if stats}
        {plural(stats.fileCount, "file", "files")} ·
        {plural(stats.directoryCount, "folder", "folders")} ·
        {formatSpeed(stats.averageSpeed)}
        {#if stats.fetchedAt}
          <span class="text-fg-muted">· <Time at={stats.fetchedAt} /></span>
        {/if}
      {:else}
        <span class="text-fg-muted">{SHARES_UNKNOWN}</span>
      {/if}
    </p>

    {#if user && figures}
      <p class="text-xs text-fg-muted">
        {plural(figures.uploads.succeeded + figures.uploads.active, "upload", "uploads")} ·
        {plural(figures.downloads.succeeded + figures.downloads.active, "download", "downloads")} ·
        {plural(figures.messages.in + figures.messages.out, "message", "messages")}
        {#if figures.messages.unread}({formatCount(figures.messages.unread)} unread){/if}
        {#if user.firstSeenAt}<br />First contact <Time at={user.firstSeenAt} />{/if}
      </p>
    {/if}

    {#if notes !== null}
      <NotesEditor username={name} {notes} disabled={false} compact />
    {:else if user?.notes}
      <p class="line-clamp-2 text-xs whitespace-pre-line text-fg-muted">
        <span class="font-medium">Note:</span>
        {user.notes}
      </p>
    {/if}
  {/if}

  {#if actions.length || menu}
    <div class="flex items-center gap-2 border-t pt-2">
      {#each actions as action (action.id)}
        <Button
          icon="start"
          size="sm"
          variant={action.id === "message" ? "primary" : "outline"}
          href={action.href}>
          <action.icon />{action.label}
        </Button>
      {/each}
      {#if menu}
        <Menu.Root onOpenChange={onmenuchange}>
          <Menu.Trigger>
            {#snippet child({ props })}
              <Button {...props} variant="ghost" size="icon-sm" class="ml-auto" aria-label="More">
                <EllipsisIcon />
              </Button>
            {/snippet}
          </Menu.Trigger>
          <Menu.Content
            bind:ref={menuBox}
            align="end"
            class="min-w-48"
            onpointerenter={(e: PointerEvent) => e.pointerType !== "touch" && onmenupointer?.(true)}
            onpointerleave={(e: PointerEvent) =>
              e.pointerType !== "touch" && onmenupointer?.(false)
            }>
            {@render menu()}
          </Menu.Content>
        </Menu.Root>
      {/if}
    </div>
  {/if}
</div>
