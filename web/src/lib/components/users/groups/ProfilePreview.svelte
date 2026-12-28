<script lang="ts">
  import { untrack } from "svelte";
  import { SvelteSet } from "svelte/reactivity";

  import LoadError from "#lib/components/LoadError.svelte";
  import Card from "#lib/components/ui/Card.svelte";
  import EmptyState from "#lib/components/ui/EmptyState.svelte";
  import * as Filter from "#lib/components/ui/filter/filter.js";
  import Flag from "#lib/components/ui/Flag.svelte";
  import Segmented from "#lib/components/ui/Segmented.svelte";
  import Skeleton from "#lib/components/ui/Skeleton.svelte";
  import * as Suggest from "#lib/components/ui/suggest/suggest.js";
  import GroupDot from "#lib/components/users/GroupDot.svelte";
  import ProfileView from "#lib/components/users/profile/ProfileView.svelte";
  import UserEntry from "#lib/components/users/UserEntry.svelte";
  import Username from "#lib/components/users/Username.svelte";
  import { columnOf } from "#lib/config/sections.js";
  import { live } from "#lib/live/live.svelte.js";
  import { ownName } from "#lib/users/actions.js";
  import type { AnswerKey } from "#lib/users/answers.js";
  import { UserFinder, userOf, userValue } from "#lib/users/finder.svelte.js";
  import { groupLabel, type GroupSummary, USER_DEFINED } from "#lib/users/groups.js";
  import { Preview } from "#lib/users/preview.svelte.js";

  // our profile as a user is sent it, one named or one made up who is blocked or in the groups
  // chosen, with the group each value comes from
  type Props = {
    /** the configured groups without default, highest first, a new array each time they are read */
    groups: GroupSummary[];
  };
  let { groups }: Props = $props();

  const WAYS = [
    { id: "user", label: "User" },
    { id: "groups", label: "Groups" }
  ] as const;
  let way = $state<(typeof WAYS)[number]["id"]>("user");

  let typed = $state("");
  let open = $state(false);
  /** the user named, null before one is; a new object each time, so naming one again reads again */
  let user = $state.raw<{ username: string } | null>(null);
  const name = $derived(typed.trim() ? typed : "");
  const finder = new UserFinder(() => name);
  const choose = (value: string) => {
    typed = userOf(value);
    user = { username: typed };
  };

  const picked = new SvelteSet<string>();
  /** previewed for a blocked user, whose groups count for nothing */
  let blocked = $state(false);
  /** the groups picked that there still are, highest first */
  const chosen = $derived(groups.map((g) => g.name).filter((group) => picked.has(group)));
  const toggle = (group: string) => {
    if (!picked.delete(group)) picked.add(group);
  };

  const asked = $derived(way === "groups" ? { groups: chosen, blocked } : user);
  const preview = new Preview(() => asked);
  // the page reads the groups again when the options change and every minute, and the preview
  // follows that read rather than the options, so it never asks for a group just deleted
  $effect(() => {
    void groups;
    void asked;
    untrack(() => void preview.load());
  });
  $effect(() =>
    live.on("users.updated", (u) => {
      if (way === "user" && u.username === user?.username) void preview.load();
    })
  );

  const shown = $derived(preview.shown?.profile);
  /** the user the profile shown is for, null for one made up */
  const shownFor = $derived(
    preview.shown && "username" in preview.shown.asked ? preview.shown.asked.username : null
  );
  const PROFILE = "Your profile";
  const BLOCKED = "Blocked users";
  /** where a figure no group sets comes from */
  const figure = $derived(shown?.blocked ? BLOCKED : "Real figure");
  const labelOf = (key: AnswerKey) => columnOf(USER_DEFINED, `answers.${key}`).label;
  const sources = $derived(
    shown
      ? [
          { label: labelOf("description"), group: shown.sources.description, else: PROFILE },
          { label: labelOf("picture"), group: shown.sources.picture, else: PROFILE },
          { label: labelOf("free_slot"), group: shown.sources.freeUploadSlot, else: figure },
          { label: labelOf("upload_slots"), group: shown.sources.uploadSlots, else: figure },
          { label: labelOf("queue_length"), group: shown.sources.queueLength, else: figure }
        ]
      : []
  );
</script>

<Card title="Profile preview" description="Your profile as others see it">
  {#snippet action()}
    <Segmented options={WAYS} bind:value={way} label="Preview for" size="sm" />
  {/snippet}
  <!-- both ways in share one place, as tall as the taller, so changing between them moves
       nothing. The one not in use is hidden from the keyboard and screen readers too -->
  <div class="grid items-start *:[grid-area:1/1]">
    <div class={[way !== "user" && "invisible"]}>
      <Suggest.Box
        bind:value={typed}
        bind:open
        first={finder.unknown ? userValue(name) : finder.first}
        listed={finder.unknown || !!finder.matches.length}
        onchoose={choose}
        autocomplete="off"
        placeholder="Username"
        aria-label="Preview for user"
        class="sm:w-64">
        <!-- entries made anew move the highlight back to the first when the users arrive -->
        {#key finder.found}
          {#if finder.unknown}
            <Suggest.Item value={userValue(name)}>
              <span class="min-w-0 truncate">Preview for {name}</span>
            </Suggest.Item>
          {/if}
          {#each finder.matches as u (u.username)}
            <Suggest.Item value={userValue(u.username)}>
              <UserEntry user={{ name: u.username, summary: u }} text={name} />
            </Suggest.Item>
          {/each}
        {/key}
      </Suggest.Box>
    </div>
    <div
      role="group"
      aria-label="Groups"
      class={["flex flex-wrap gap-inline", way !== "groups" && "invisible"]}>
      <Filter.Chip pressed={blocked} onclick={() => (blocked = !blocked)}>{BLOCKED}</Filter.Chip>
      {#each groups as g (g.name)}
        <Filter.Chip pressed={picked.has(g.name)} onclick={() => toggle(g.name)}>
          <span class="flex items-center gap-1.5">
            <GroupDot color={g.color} />{groupLabel(g.name)}
          </span>
        </Filter.Chip>
      {/each}
    </div>
  </div>
  <LoadError loader={preview} />
  <!-- as tall empty and loading as with a short profile in it, so an answer moves nothing -->
  <div
    class="flex min-h-96 flex-col sm:min-h-72"
    aria-busy={asked !== null && preview.stale && !preview.error}>
    {#if asked === null}
      <EmptyState title="No user chosen" class="my-auto" />
    {:else if shown}
      <div
        class={[
          "flex flex-col gap-group transition-opacity duration-(--motion-fast)",
          preview.stale && "opacity-50"
        ]}>
        <p class="flex min-w-0 flex-wrap items-center gap-x-2 gap-y-1 text-sm">
          {#if shownFor !== null}<Username name={shownFor} class="font-medium" />{/if}
          <Flag code={shown.countryCode} />
          <span class="text-fg-muted">
            {shown.blocked ? BLOCKED : groupLabel(shown.group)}
          </span>
        </p>
        {#key shownFor}
          <ProfileView
            name={ownName() ?? ""}
            pictureUrl={shown.pictureUrl}
            alt="Profile picture shown to the user"
            description={shown.description}
            uploadSlots={shown.uploadSlots}
            freeUploadSlot={shown.freeUploadSlot}
            queueLength={shown.queueLength} />
        {/key}
        <dl class="grid grid-cols-[auto_minmax(0,1fr)] gap-x-4 gap-y-1 text-xs">
          {#each sources as source (source.label)}
            <dt class="text-fg-muted">{source.label}</dt>
            <dd class={["wrap-anywhere", source.group && "font-medium"]}>
              {source.group ? groupLabel(source.group) : source.else}
            </dd>
          {/each}
        </dl>
      </div>
    {:else if !preview.error}
      <Skeleton class="flex-1" />
    {/if}
  </div>
</Card>
