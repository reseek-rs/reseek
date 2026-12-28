<script lang="ts">
  import { api, byUser } from "#lib/api/client.js";
  import LoadError from "#lib/components/LoadError.svelte";
  import Card from "#lib/components/ui/Card.svelte";
  import EmptyState from "#lib/components/ui/EmptyState.svelte";
  import Flag from "#lib/components/ui/Flag.svelte";
  import Skeleton from "#lib/components/ui/Skeleton.svelte";
  import * as Suggest from "#lib/components/ui/suggest/suggest.js";
  import ProfileView from "#lib/components/users/profile/ProfileView.svelte";
  import UserEntry from "#lib/components/users/UserEntry.svelte";
  import Username from "#lib/components/users/Username.svelte";
  import { keepCurrent } from "#lib/live/keep.svelte.js";
  import { live } from "#lib/live/live.svelte.js";
  import { Loader } from "#lib/loader.svelte.js";
  import { call } from "#lib/request.js";
  import { ownName } from "#lib/users/actions.js";
  import { UserFinder, userOf, userValue } from "#lib/users/finder.svelte.js";
  import { groupLabel } from "#lib/users/groups.js";

  // our profile as a named user is sent it, with the group each value comes from. It is of the
  // options as saved, so it is read again when they or the users' groups change
  let typed = $state("");
  let open = $state(false);
  /** the user the preview is for, null before one is named */
  let asked = $state<string | null>(null);

  const name = $derived(typed.trim() ? typed : "");
  const finder = new UserFinder(() => name);
  const preview = new Loader(() =>
    call(() => api.GET("/api/v0/profile/preview/{username}", { params: byUser(asked ?? "") }))
  );
  const reload = () => {
    if (asked !== null) void preview.load();
  };
  keepCurrent(reload, () => "users");
  $effect(() => live.on("application.options", reload));
  $effect(() =>
    live.on("users.updated", (u) => {
      if (u.username === asked) reload();
    })
  );

  const choose = (value: string) => {
    typed = userOf(value);
    // the error is of the user named before
    if (preview.error && typed !== asked) preview.clear();
    asked = typed;
    reload();
  };

  const shown = $derived(preview.data);
  /** what is shown is still that of the user named before */
  const stale = $derived(shown?.username !== asked);
  /** the load for the user named failed, so what is still held is another user's */
  const failed = $derived(stale && !!preview.error);
  const PROFILE = "Your profile";
  const REAL = "Real figure";
  const sources = $derived(
    shown
      ? [
          { label: "Profile text", group: shown.sources.description, else: PROFILE },
          { label: "Profile picture", group: shown.sources.picture, else: PROFILE },
          { label: "Free upload slot", group: shown.sources.freeUploadSlot, else: REAL },
          { label: "Upload slots", group: shown.sources.uploadSlots, else: REAL },
          { label: "Queue length", group: shown.sources.queueLength, else: REAL }
        ]
      : []
  );
</script>

<Card title="Profile preview" description="Your profile as a user sees it">
  {#snippet action()}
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
  {/snippet}
  <LoadError loader={preview} />
  <!-- as tall empty and loading as with a short profile in it, so an answer moves nothing -->
  <div class="flex min-h-96 flex-col sm:min-h-72" aria-busy={asked !== null && stale && !failed}>
    {#if asked === null}
      <EmptyState title="No user chosen" class="my-auto" />
    {:else if shown && !failed}
      <div
        class={[
          "flex flex-col gap-group transition-opacity duration-(--motion-fast)",
          stale && "opacity-50"
        ]}>
        <p class="flex min-w-0 flex-wrap items-center gap-x-2 gap-y-1 text-sm">
          <Username name={shown.username} class="font-medium" />
          <Flag code={shown.countryCode} />
          <span class="text-fg-muted">{groupLabel(shown.group)}</span>
        </p>
        {#key shown.username}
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
    {:else if !failed}
      <Skeleton class="flex-1" />
    {/if}
  </div>
</Card>
