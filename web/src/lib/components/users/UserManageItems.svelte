<script lang="ts">
  import BanIcon from "@lucide/svelte/icons/ban";
  import ShieldCheckIcon from "@lucide/svelte/icons/shield-check";
  import UserCheckIcon from "@lucide/svelte/icons/user-check";
  import UserPlusIcon from "@lucide/svelte/icons/user-plus";
  import UsersIcon from "@lucide/svelte/icons/users";

  import * as Menu from "#lib/components/ui/menu/menu.js";
  import Tooltip from "#lib/components/ui/Tooltip.svelte";
  import { Busy } from "#lib/feedback/busy.svelte.js";
  import type { Outcome } from "#lib/request.js";
  import { befriend, configBlocked, regroup, setBuddy, userGroups } from "#lib/users/actions.js";
  import { toggleBlock } from "#lib/users/block.svelte.js";
  import { chosenGroups, withGroup, withoutGroup } from "#lib/users/groups.js";
  import { users } from "#lib/users/users.svelte.js";
  import { BUDDY, CONFIG_BLOCKED } from "#lib/wording.js";

  import GroupDot from "./GroupDot.svelte";

  // a menu's buddy and block items, for a user `canManage` allows; a buddy also has the notify
  // choice, and the groups they are in by hand can be changed
  type Props = {
    name: string;
    /** the pointer entered or left the menu of groups, which renders outside the menu it is in */
    onsubpointer?: (inside: boolean) => void;
  };
  let { name, onsubpointer }: Props = $props();

  const user = $derived(users.get(name));
  $effect(() => void users.load(name));
  // until their summary is here the items would say what is true of a stranger, so they wait.
  // A summary that can't be read leaves them as a stranger's, and the daemon decides
  const arriving = $derived(users.arriving(name));

  const busy = new Busy();
  const groups = $derived(userGroups());
  const chosen = $derived(chosenGroups(user?.groups ?? []));
  const write = (change: () => Promise<Outcome<unknown>>) =>
    busy.run(async () => {
      const outcome = await change();
      if (outcome.ok) await users.load(name, { fresh: true });
      return outcome;
    });
</script>

<Menu.Item disabled={arriving} onSelect={() => write(() => setBuddy(name, !user?.buddy))}>
  {#if user?.buddy}<UserCheckIcon />{BUDDY.remove}{:else}<UserPlusIcon />{BUDDY.add}{/if}
</Menu.Item>
{#if user?.buddy}
  {const buddy = $derived(user.buddy)}
  <Tooltip text={BUDDY.notifyHint} side="right">
    {#snippet child({ props })}
      <Menu.CheckboxItem
        {...props}
        checked={buddy.notifyPresence}
        onCheckedChange={(on) => write(() => befriend(name, { notifyPresence: on }))}>
        {BUDDY.notify}
      </Menu.CheckboxItem>
    {/snippet}
  </Tooltip>
{/if}
{#if groups.length}
  <Menu.Sub>
    <Menu.SubTrigger disabled={arriving}>
      <span class="flex items-center gap-2"><UsersIcon />Groups</span>
    </Menu.SubTrigger>
    <Menu.SubContent
      class="min-w-48"
      onpointerenter={(e: PointerEvent) => e.pointerType !== "touch" && onsubpointer?.(true)}
      onpointerleave={(e: PointerEvent) => e.pointerType !== "touch" && onsubpointer?.(false)}>
      {#each groups as g (g.name)}
        {const byRule = $derived(
          !chosen.includes(g.name) && user?.groups.some((held) => held.name === g.name)
        )}
        <Menu.CheckboxItem
          checked={chosen.includes(g.name)}
          onCheckedChange={(on) =>
            write(() =>
              regroup(name, (held) => (on ? withGroup(held, g.name) : withoutGroup(held, g.name)))
            )
          }>
          <span class="flex min-w-0 items-center gap-2">
            <GroupDot color={g.color} /><span class="truncate">{g.name}</span>
          </span>
          {#if byRule}<span class="text-xs text-fg-muted">By rule</span>{/if}
        </Menu.CheckboxItem>
      {/each}
    </Menu.SubContent>
  </Menu.Sub>
{/if}
<Tooltip text={configBlocked(user?.block) ? CONFIG_BLOCKED : undefined} side="right">
  {#snippet child({ props })}
    <Menu.Item
      {...props}
      disabled={arriving || configBlocked(user?.block)}
      onSelect={() => toggleBlock(name, !!user?.block)}>
      {#if user?.block}<ShieldCheckIcon />Unblock{:else}<BanIcon />Block{/if}
    </Menu.Item>
  {/snippet}
</Tooltip>
