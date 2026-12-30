<script lang="ts">
  import { goto } from "$app/navigation";
  import ArrowUpFromLineIcon from "@lucide/svelte/icons/arrow-up-from-line";
  import CircleCheckIcon from "@lucide/svelte/icons/circle-check";
  import CircleXIcon from "@lucide/svelte/icons/circle-x";
  import EraserIcon from "@lucide/svelte/icons/eraser";
  import FolderOpenIcon from "@lucide/svelte/icons/folder-open";
  import IdCardIcon from "@lucide/svelte/icons/id-card";
  import ListPlusIcon from "@lucide/svelte/icons/list-plus";
  import LockIcon from "@lucide/svelte/icons/lock";
  import SearchIcon from "@lucide/svelte/icons/search";
  import XIcon from "@lucide/svelte/icons/x";
  import { fly, slide } from "svelte/transition";

  import {
    activity,
    activityPrefs,
    type ActivityEntry,
    type ActivityType,
    DOCK_HEIGHT,
    DOCK_MIN,
    dockMax,
    KEPT
  } from "#lib/activity/activity.svelte.js";
  import { activityParts, activityText, KINDS, kindOf } from "#lib/activity/text.js";
  import Button from "#lib/components/ui/Button.svelte";
  import EmptyState from "#lib/components/ui/EmptyState.svelte";
  import * as Filter from "#lib/components/ui/filter/filter.js";
  import LogTime from "#lib/components/ui/LogTime.svelte";
  import Notice from "#lib/components/ui/Notice.svelte";
  import ResizeHandle from "#lib/components/ui/ResizeHandle.svelte";
  import Tooltip from "#lib/components/ui/Tooltip.svelte";
  import Username from "#lib/components/users/Username.svelte";
  import { formatBytes, formatCount, getFileName } from "#lib/format.js";
  import type { ActiveFilter } from "#lib/lists/filtered.js";
  import { freezesWhileUsed } from "#lib/lists/interaction.svelte.js";
  import { ListControl } from "#lib/lists/list.svelte.js";
  import { keepCurrent } from "#lib/live/keep.svelte.js";
  import { roomHref, userHref } from "#lib/nav.js";
  import { isSucceeded } from "#lib/transfers/states.js";
  import { motionFast } from "#lib/ui/motion.js";
  import { viewport } from "#lib/ui/viewport.svelte.js";

  // what other users do with us on the network: a panel at the bottom of every screen, opened
  // from the footer or with Ctrl+J, so it stays in view whatever screen is open
  $effect(() => activity.follow());

  /** the docked height: the remembered one, or less in a window too short for it */
  let height = $state(Math.min(activityPrefs.height, dockMax()));
  /** the height in effect, which a window made shorter since lowers */
  const docked = $derived(Math.min(height, dockMax()));
  /** docked it opens and closes by its height, which moves the content with it; a sheet rises */
  const drawer = (node: Element) =>
    viewport.phone
      ? fly(node, { y: 24, duration: motionFast() })
      : slide(node, { duration: motionFast() });
  keepCurrent(() => void activity.load(), undefined, activity.entries.freeze);

  const hidden = $derived(new Set(activityPrefs.hidden));
  const shown = $derived(activity.shown.filter((e) => !hidden.has(kindOf(e.kind.type))));
  const toggle = (type: ActivityType) =>
    (activityPrefs.hidden = hidden.has(type)
      ? activityPrefs.hidden.filter((t) => t !== type)
      : [...activityPrefs.hidden, type]);

  let grid = $state<HTMLElement | null>(null);
  const filters = $derived<ActiveFilter[]>(
    KINDS.filter((k) => hidden.has(k.type)).map((k) => ({
      id: k.type,
      label: `${k.label} hidden`,
      clear: () => (activityPrefs.hidden = activityPrefs.hidden.filter((t) => t !== k.type))
    }))
  );

  const list = new ListControl<ActivityEntry>({
    lines: () => shown,
    key: (e) => String(e.id),
    id: (e) => String(e.id),
    // Enter opens the user's profile, or the room for a room's change
    onopen: (e) => {
      if (e.username) void goto(userHref(e.username));
      else if (e.kind.type === "privateRoom") void goto(roomHref(e.kind.roomName));
    }
  });

  const ICONS = {
    browse: FolderOpenIcon,
    profile: IdCardIcon,
    search: SearchIcon,
    queued: ListPlusIcon,
    uploadStarted: ArrowUpFromLineIcon,
    uploadEnded: CircleCheckIcon,
    privateRoom: LockIcon
  } as const;
</script>

<!-- on a wide screen the log is a panel in the shell, above the footer, that takes its height
     from the content area and slides it up as it opens; a phone has no room to spare for one,
     so there it is a sheet over the bottom of the screen, standing on the footer at the height
     the shell measures for it. The slide is local: a dock open when the app starts is just
     there, rather than squeezing the screen as it loads -->
<section
  aria-label="Activity on the network"
  class={[
    "flex flex-col border-t",
    viewport.phone
      ? "fixed inset-x-0 bottom-(--bottom-h) z-20 h-72 max-h-[45svh] bg-surface/95 safe-r safe-l shadow-raised backdrop-blur-md"
      : "relative bg-surface"
  ]}
  style:height={viewport.phone ? undefined : `${docked}px`}
  transition:drawer>
  {#if !viewport.phone}
    <ResizeHandle
      bind:value={height}
      min={DOCK_MIN}
      max={dockMax()}
      initial={DOCK_HEIGHT}
      edge="top"
      label="Activity log height"
      onchange={(h) => (activityPrefs.height = h)}
      class="absolute inset-x-0 -top-1 z-10 h-2" />
  {/if}
  <header class="flex flex-wrap items-center gap-2 border-b px-gutter py-1.5">
    <h2 class="text-sm font-medium">Activity</h2>
    <span class="text-xs text-fg-muted">Latest {formatCount(KEPT)}</span>
    <div class="ml-auto flex flex-wrap items-center gap-1">
      <Filter.Panel {filters}>
        <Filter.Group label="Show">
          {#each KINDS as k (k.type)}
            <Filter.Chip
              pressed={!hidden.has(k.type)}
              hides
              class="h-6 pr-2 pl-1.5 text-xs"
              onclick={() => toggle(k.type)}>
              {k.label}
            </Filter.Chip>
          {/each}
        </Filter.Group>
      </Filter.Panel>
      <Tooltip text="Clear list">
        {#snippet child({ props })}
          <Button
            {...props}
            variant="ghost"
            size="icon-sm"
            aria-label="Clear list"
            onclick={() => activity.clearView()}>
            <EraserIcon />
          </Button>
        {/snippet}
      </Tooltip>
      <Tooltip text="Close activity log">
        {#snippet child({ props })}
          <Button
            {...props}
            variant="ghost"
            size="icon-sm"
            aria-label="Close activity log"
            onclick={() => (activityPrefs.open = false)}>
            <XIcon />
          </Button>
        {/snippet}
      </Tooltip>
    </div>
  </header>
  {#if activity.error}
    <Notice kind="error">
      {activity.error}
      {#snippet action()}
        <Button variant="outline" size="sm" onclick={() => void activity.load()}>Retry</Button>
      {/snippet}
    </Notice>
  {/if}
  <Filter.Summary
    {filters}
    shown={shown.length}
    total={activity.shown.length}
    noun={["entry", "entries"]}
    refocus={() => grid?.focus()}
    class="mx-gutter mt-1.5" />
  <div
    bind:this={grid}
    class="min-h-0 flex-1 overflow-y-auto px-gutter py-1 text-sm outline-none focus-visible:ring-2 focus-visible:ring-accent focus-visible:ring-inset"
    role="grid"
    aria-label="Activity"
    aria-multiselectable="true"
    aria-activedescendant={list.activeId}
    tabindex="0"
    {@attach list.attach}
    {@attach freezesWhileUsed(activity.entries.freeze)}>
    {#each shown as e, i (e.id)}
      {const k = $derived(e.kind)}
      {const Icon = $derived(
        k.type === "uploadEnded" && !isSucceeded(k.state) ? CircleXIcon : ICONS[k.type]
      )}
      <div
        role="row"
        {...list.line(e, i)}
        aria-label={activityText(e, formatBytes)}
        class="log-row">
        <LogTime at={e.at} />
        <span role="gridcell" class="flex justify-center pt-1">
          <Icon
            class={[
              "size-3.5",
              k.type === "uploadEnded"
                ? isSucceeded(k.state)
                  ? "text-success-icon"
                  : "text-danger"
                : "text-fg-muted"
            ]} />
        </span>
        <!-- up to two lines, so a long file name hides less of what follows it -->
        <span role="gridcell" class="line-clamp-2 min-w-0 wrap-anywhere">
          {#each activityParts(e, formatBytes) as part, n (n)}
            {#if part.kind === "user"}
              <Username name={part.name} />
            {:else if part.kind === "file"}
              <Tooltip text={part.path} dense>
                {#snippet child({ props })}
                  <span {...props} class="font-medium">
                    {getFileName(part.path)}
                  </span>
                {/snippet}
              </Tooltip>
            {:else if part.kind === "room"}
              <a class="font-medium text-accent hover:underline" href={roomHref(part.name)}>
                {part.name}
              </a>
            {:else if part.kind === "strong"}
              <span class="font-medium tabular-nums">
                {part.text}
              </span>
            {:else if part.kind === "failed"}
              <span class="text-danger">
                {part.text}
              </span>
            {:else if part.kind === "muted"}
              <span class="text-fg-muted">
                {part.text}
              </span>
            {:else}
              {part.text}
            {/if}
          {/each}
        </span>
      </div>
    {:else}
      {#if activity.shown.length}
        <Filter.Empty
          {filters}
          total={activity.shown.length}
          noun={["entry", "entries"]}
          refocus={() => grid?.focus()} />
      {:else}
        <EmptyState icon={FolderOpenIcon} title="No activity yet" />
      {/if}
    {/each}
  </div>
</section>
