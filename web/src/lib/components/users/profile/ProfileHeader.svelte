<script lang="ts">
  import { goto } from "$app/navigation";
  import BanIcon from "@lucide/svelte/icons/ban";
  import BellIcon from "@lucide/svelte/icons/bell";
  import BellOffIcon from "@lucide/svelte/icons/bell-off";
  import ChevronDownIcon from "@lucide/svelte/icons/chevron-down";
  import CopyIcon from "@lucide/svelte/icons/copy";
  import EllipsisIcon from "@lucide/svelte/icons/ellipsis";
  import ExternalLinkIcon from "@lucide/svelte/icons/external-link";
  import GiftIcon from "@lucide/svelte/icons/gift";
  import RefreshCwIcon from "@lucide/svelte/icons/refresh-cw";
  import ShieldCheckIcon from "@lucide/svelte/icons/shield-check";
  import Trash2Icon from "@lucide/svelte/icons/trash-2";
  import UserCheckIcon from "@lucide/svelte/icons/user-check";
  import UserMinusIcon from "@lucide/svelte/icons/user-minus";
  import UserPlusIcon from "@lucide/svelte/icons/user-plus";

  import { api, byUser, type Schemas } from "#lib/api/client.js";
  import { app } from "#lib/app.svelte.js";
  import Badge from "#lib/components/ui/Badge.svelte";
  import Button from "#lib/components/ui/Button.svelte";
  import Checkbox from "#lib/components/ui/Checkbox.svelte";
  import Dialog from "#lib/components/ui/Dialog.svelte";
  import Flag from "#lib/components/ui/Flag.svelte";
  import * as Menu from "#lib/components/ui/menu/menu.js";
  import Spinner from "#lib/components/ui/Spinner.svelte";
  import Time from "#lib/components/ui/Time.svelte";
  import Tooltip from "#lib/components/ui/Tooltip.svelte";
  import Avatar from "#lib/components/users/Avatar.svelte";
  import GroupBadge from "#lib/components/users/GroupBadge.svelte";
  import Presence from "#lib/components/users/Presence.svelte";
  import Username from "#lib/components/users/Username.svelte";
  import { Busy } from "#lib/feedback/busy.svelte.js";
  import { copyText } from "#lib/feedback/clipboard.svelte.js";
  import { toast } from "#lib/feedback/toast.svelte.js";
  import { exactTime, formatBytes, formatSpeed, plural } from "#lib/format.js";
  import { href, userHref } from "#lib/nav.js";
  import { call } from "#lib/request.js";
  import { session } from "#lib/session.svelte.js";
  import { clock } from "#lib/ui/clock.svelte.js";
  import { befriend, canManage, configBlocked, reach, setBuddy } from "#lib/users/actions.js";
  import { blockEnd, blocking, unblock } from "#lib/users/block.svelte.js";
  import { buddyBadge, queueOf } from "#lib/users/groups.js";
  import { PRESENCE_NAME } from "#lib/users/presenceName.js";
  import { pictureOf, SHARES_UNKNOWN } from "#lib/users/profile.svelte.js";
  import { BUDDY, CONFIG_BLOCKED } from "#lib/wording.js";

  import GivePrivileges from "./GivePrivileges.svelte";

  type Props = {
    profile: Schemas["UserProfile"];
    /** a refresh from the network is running */
    refreshing: boolean;
    onrefresh: () => void;
    /** something changed the user: read the profile again */
    onchanged: () => void;
  };

  let { profile: p, refreshing, onrefresh, onchanged }: Props = $props();

  const name = $derived(p.username);
  const write = $derived(session.can("readWrite"));
  const admin = $derived(session.can("administrator"));
  const stats = $derived(p.statistics);
  const queue = $derived(queueOf(p));
  /** when the user was last online and when we first and last heard from them, as far as known */
  const contacts = $derived(
    [
      { label: "Last online", at: p.presence === "offline" ? p.presenceAt : null },
      { label: "First contact", at: p.firstSeenAt },
      { label: "Last contact", at: p.lastSeenAt }
    ].flatMap(({ label, at }) => (at ? [{ label, at }] : []))
  );

  /** someone else, whom our privileges can be given to */
  const other = $derived(name !== app.state?.user.username);

  let giving = $state(false);
  let deleting = $state(false);
  let purge = $state(false);
  const forgetting = new Busy();

  /** Runs a write and reads the profile again after it, or says why it failed */
  const run = async (write: () => Promise<{ ok: boolean; error?: string }>) => {
    const outcome = await write();
    if (!outcome.ok) toast(outcome.error ?? "The request failed", "error");
    onchanged();
  };
  const mute = (on: boolean) =>
    call(() =>
      on
        ? api.PUT("/api/v0/users/{username}/mute", { params: byUser(name) })
        : api.DELETE("/api/v0/users/{username}/mute", { params: byUser(name) })
    );
  const remove = async () => {
    const outcome = await forgetting.run(
      () =>
        call(() =>
          api.DELETE("/api/v0/users/{username}", {
            params: { path: byUser(name).path, query: { ...byUser(name).query, purge } }
          })
        ),
      `Removed ${name} from the user list`
    );
    if (!outcome?.ok) return;
    deleting = false;
    void goto(href("/users"));
  };
</script>

<!-- figures joined by dots, the line breaking only between them -->
{#snippet facts(list: string[])}
  {#each list as fact, i (i)}
    {#if i}{" "}{/if}<span class="whitespace-nowrap">{fact}{i < list.length - 1 ? " ·" : ""}</span>
  {/each}
{/snippet}

<section class="flex flex-col gap-4">
  <div class="flex flex-wrap items-start gap-4">
    <Avatar {name} pictureUrl={pictureOf(name, p)} link={false} class="size-16 text-2xl" />
    <div class="flex min-w-0 flex-1 flex-col gap-1.5">
      <div class="flex flex-wrap items-center gap-2">
        <!-- the name wraps rather than cut, and its presence dot stays beside it -->
        <span class="flex min-w-0 items-center gap-2">
          <Presence
            presence={p.presence}
            text={
              p.presence && p.presenceAt
                ? `${PRESENCE_NAME[p.presence]} since ${exactTime(p.presenceAt)}`
                : undefined
            } />
          <h1 class="min-w-0 font-mono text-2xl tracking-tight" aria-label={name}>
            <Username plain {name} wrap class="font-semibold" />
          </h1>
        </span>
        <Tooltip text="Copy username">
          {#snippet child({ props })}
            <Button
              {...props}
              variant="ghost"
              size="icon-sm"
              aria-label="Copy username"
              onclick={() => void copyText(name)}>
              <CopyIcon />
            </Button>
          {/snippet}
        </Tooltip>
        {#if !p.known}<Badge tone="outline">Not seen before</Badge>{/if}
        {#if p.isPrivileged}<Badge tone="warning">privileged</Badge>{/if}
        <Flag code={p.countryCode} />
        {#if queue}<GroupBadge group={queue} queue />{/if}
        {#if p.block}
          {const b = $derived(p.block)}
          <Tooltip
            text={[b.reason, blockEnd(b, clock.now)].filter(Boolean).join(", ") || undefined}
            spoken>
            {#snippet child({ props })}
              <Badge {...props} tone="danger">blocked</Badge>
            {/snippet}
          </Tooltip>
        {/if}
        {#if buddyBadge(p)}<Badge tone="info">{BUDDY.badge}</Badge>{/if}
      </div>
      <!-- wraps between figures, so a figure, and how long ago, moves to the next line whole -->
      <p class="flex flex-wrap items-center gap-x-1.5 text-sm">
        {#if stats}
          {@render facts([
            plural(stats.fileCount, "file", "files"),
            plural(stats.directoryCount, "folder", "folders"),
            formatSpeed(stats.averageSpeed),
            plural(stats.uploadCount, "upload", "uploads")
          ])}
        {:else}
          <span class="text-fg-muted">{SHARES_UNKNOWN}</span>
        {/if}
        {#if refreshing}
          <Spinner class="size-3.5" label="Refreshing" />
        {:else if stats}
          <span class="text-xs whitespace-nowrap text-fg-muted">
            <Time at={stats.fetchedAt} />
          </span>
        {/if}
      </p>
      {#if p.known}
        <p class="text-xs text-fg-muted">
          {#each contacts as { label, at }, i (label)}
            {#if i}{" · "}{/if}{label} <Time {at} />
          {/each}
        </p>
        <p class="text-xs text-fg-muted">
          {@render facts([
            `${plural(p.figures.downloads.succeeded, "download", "downloads")} (${formatBytes(p.figures.downloads.bytes)})`,
            `${plural(p.figures.uploads.succeeded, "upload", "uploads")} (${formatBytes(p.figures.uploads.bytes)})`,
            plural(p.figures.messages.in + p.figures.messages.out, "message", "messages")
          ])}
        </p>
      {/if}
    </div>
  </div>

  <div class="flex flex-wrap items-center gap-inline" role="toolbar" aria-label="User actions">
    {#each reach(name, { only: ["message", "shares", "search"] }) as action (action.id)}
      <Button icon="start" variant="outline" size="sm" href={action.href}>
        <action.icon />{action.label}
      </Button>
    {/each}
    <Button icon="start" variant="outline" size="sm" disabled={refreshing} onclick={onrefresh}>
      <RefreshCwIcon />Refresh
    </Button>
    {#if write && p.known}
      {#if canManage(name)}
        {#if p.block}
          <Tooltip text={configBlocked(p.block) ? CONFIG_BLOCKED : undefined}>
            {#snippet child({ props })}
              <Button
                icon="start"
                {...props}
                variant="outline"
                size="sm"
                aria-disabled={configBlocked(p.block) || undefined}
                onclick={() => void unblock(name).then(onchanged)}>
                <ShieldCheckIcon />Unblock
              </Button>
            {/snippet}
          </Tooltip>
        {:else}
          <Button icon="start" variant="outline" size="sm" onclick={() => blocking.ask(name)}>
            <BanIcon />Block
          </Button>
        {/if}
        {#if p.buddy}
          {const buddy = $derived(p.buddy)}
          <Menu.Root>
            <Menu.Trigger>
              {#snippet child({ props })}
                <Button icon="both" {...props} variant="outline" size="sm">
                  <UserCheckIcon />{BUDDY.noun}<ChevronDownIcon />
                </Button>
              {/snippet}
            </Menu.Trigger>
            <Menu.Content align="start">
              <Tooltip text={BUDDY.notifyHint} side="right">
                {#snippet child({ props })}
                  <Menu.CheckboxItem
                    {...props}
                    checked={buddy.notifyPresence}
                    onCheckedChange={(on) =>
                      void run(() => befriend(name, { notifyPresence: on }))
                    }>
                    {BUDDY.notify}
                  </Menu.CheckboxItem>
                {/snippet}
              </Tooltip>
              <Menu.Separator />
              <Menu.Item onSelect={() => void run(() => setBuddy(name, false))}>
                <UserMinusIcon />{BUDDY.remove}
              </Menu.Item>
            </Menu.Content>
          </Menu.Root>
        {:else}
          <Button
            icon="start"
            variant="outline"
            size="sm"
            onclick={() => void run(() => setBuddy(name, true))}>
            <UserPlusIcon />{BUDDY.add}
          </Button>
        {/if}
      {/if}
      <Button
        icon="start"
        variant="outline"
        size="sm"
        onclick={() => void run(() => mute(!p.muted))}>
        {#if p.muted}<BellIcon />Unmute{:else}<BellOffIcon />Mute{/if}
      </Button>
    {/if}
    <Menu.Root>
      <Menu.Trigger>
        {#snippet child({ props })}
          <Button {...props} variant="ghost" size="icon-sm" aria-label="More">
            <EllipsisIcon />
          </Button>
        {/snippet}
      </Menu.Trigger>
      <Menu.Content align="start">
        <Menu.Item onSelect={() => void copyText(name)}><CopyIcon />Copy username</Menu.Item>
        <Menu.Item onSelect={() => window.open(userHref(name), "_blank", "noopener")}>
          <ExternalLinkIcon />Open in new tab
        </Menu.Item>
        {#if admin && other}
          <Menu.Item onSelect={() => (giving = true)}><GiftIcon />Give privileges</Menu.Item>
        {/if}
        {#if admin && p.known}
          <Menu.Separator />
          <Menu.Item onSelect={() => (deleting = true)}><Trash2Icon />Forget user</Menu.Item>
        {/if}
      </Menu.Content>
    </Menu.Root>
  </div>
</section>

<GivePrivileges username={name} bind:open={giving} />

<Dialog
  bind:open={deleting}
  busy={forgetting.running}
  title={`Forget ${name}?`}
  description="Their notes, groups and block are deleted too. They are listed again after any new interaction.">
  <label class="flex items-center gap-2 text-sm">
    <Checkbox checked={purge} onCheckedChange={(on) => (purge = on)} />
    Also remove the transfers and messages with this user
  </label>
  {#snippet footer()}
    <Button variant="ghost" disabled={forgetting.running} onclick={() => (deleting = false)}>
      Cancel
    </Button>
    <Button variant="danger" disabled={forgetting.running} onclick={() => void remove()}>
      Forget
    </Button>
  {/snippet}
</Dialog>
