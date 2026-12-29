<script lang="ts">
  import { beforeNavigate } from "$app/navigation";
  import { untrack } from "svelte";

  import { api } from "#lib/api/client.js";
  import LoadError from "#lib/components/LoadError.svelte";
  import Button from "#lib/components/ui/Button.svelte";
  import Card from "#lib/components/ui/Card.svelte";
  import Notice from "#lib/components/ui/Notice.svelte";
  import Skeleton from "#lib/components/ui/Skeleton.svelte";
  import TemplateText from "#lib/components/users/TemplateText.svelte";
  import UserCard from "#lib/components/users/UserCard.svelte";
  import { editability, pageNotice } from "#lib/config/editability.js";
  import type { OptionKey } from "#lib/config/keys.js";
  import { fieldOf } from "#lib/config/sections.js";
  import { valueAt } from "#lib/config/values.js";
  import { adminView } from "#lib/config/view.svelte.js";
  import { changedText, inTurn, writeFromPage } from "#lib/config/write.js";
  import { toast } from "#lib/feedback/toast.svelte.js";
  import { plural } from "#lib/format.js";
  import { call, type Outcome } from "#lib/request.js";
  import { session } from "#lib/session.svelte.js";
  import { objectUrl } from "#lib/ui/objecturl.svelte.js";
  import { ownName } from "#lib/users/actions.js";
  import {
    INTERESTS_HINT,
    OwnInterests,
    interestsEditability,
    sideLabel
  } from "#lib/users/interests.svelte.js";
  import { pictureUpload } from "#lib/users/picture.js";
  import { ownProfile } from "#lib/users/profile.svelte.js";
  import { users } from "#lib/users/users.svelte.js";

  import AccountCard from "./AccountCard.svelte";
  import InterestsEditor from "./InterestsEditor.svelte";
  import PicturePicker from "./PicturePicker.svelte";
  import ProfileView from "./ProfileView.svelte";

  /** the option that holds the profile text */
  const DESCRIPTION: OptionKey = "soulseek.description";

  // everything about our own profile: what others are sent and the account behind it, with how
  // others see it always in view, beside the editors or above them on a phone

  const admin = $derived(session.can("administrator"));
  const view = adminView();
  ownProfile.need();
  const interests = new OwnInterests(view);

  const profile = $derived(ownProfile.data);
  const name = $derived(ownName() ?? "");
  const remote = $derived(
    valueAt(view.data?.values, "remote_configuration" satisfies OptionKey) === true
  );
  const textEdit = $derived(view.data ? editability(view.data, DESCRIPTION, "page") : null);
  const pictureEdit = $derived(
    view.data ? editability(view.data, "soulseek.picture" satisfies OptionKey, "page") : null
  );
  const canText = $derived(admin && remote && !!textEdit && textEdit.mode !== "locked");
  const canPicture = $derived(admin && remote && !!pictureEdit && pictureEdit.mode !== "locked");
  const interestsEdit = $derived(view.data ? interestsEditability(view.data) : null);
  const canInterests = $derived(
    admin && remote && !!interestsEdit && interestsEdit.mode !== "locked"
  );
  const passwordEdit = $derived(
    view.data ? editability(view.data, "soulseek.password" satisfies OptionKey, "page") : null
  );
  // a variable or flag that sets the password keeps it from being saved, but the server takes a
  // new one all the same and reseek logs in with it until it stops
  const passwordFixedBy = $derived.by(() => {
    const source = view.data?.fields["soulseek.password" satisfies OptionKey]?.source;
    if (source?.layer === "env") return source.var;
    if (source?.layer === "cli") return source.flag;
    return null;
  });
  const canPassword = $derived(
    admin &&
      remote &&
      !!passwordEdit &&
      (passwordEdit.mode !== "locked" || passwordFixedBy !== null)
  );
  // the server takes a new password at once, so the one in the configuration stops working
  const passwordNotice = $derived(
    passwordEdit?.mode === "runtime"
      ? `${passwordEdit.notice}. Add the new password to the configuration too.`
      : (passwordEdit?.notice ?? null)
  );

  let text = $state("");
  /** the text as saved, which the draft is compared with */
  let saved = $state<string | null>(null);
  let picked = $state<File | null>(null);
  const shownPick = objectUrl(() => picked);
  const pickedUrl = $derived(shownPick.url);
  let removed = $state(false);
  let error = $state("");
  let saving = $state(false);

  // the text a save is made from is the one in the options it is checked against; a role that may
  // not read them is shown the profile's
  const held = $derived(
    view.data ? (valueAt(view.data.values, DESCRIPTION) as string) : profile?.description
  );
  // the saved text arrives, or changes elsewhere while nothing is typed: the draft follows it
  $effect(() => {
    const from = held;
    if (from === undefined) return;
    untrack(() => {
      if (saved === null || text === saved) text = from;
      saved = from;
    });
  });

  const shownLists = $derived([
    { title: sideLabel("liked"), list: interests.lists.liked },
    { title: sideLabel("hated"), list: interests.lists.hated }
  ]);
  const dirty = $derived((saved !== null && text !== saved) || !!picked || removed);
  const shownPicture = $derived(removed ? null : (profile?.pictureUrl ?? null));
  const pictureAlt = $derived(pickedUrl ? "Your new profile picture" : "Your profile picture");

  const pick = (file: File) => {
    error = "";
    picked = file;
    removed = false;
  };

  const discard = () => {
    text = saved ?? "";
    picked = null;
    removed = false;
    error = "";
  };

  /**
   * Saves the draft as it is now; what changes while it runs stays a change to save, and the
   * save is over once the profile and the options have been read again. Each part is cleared as
   * it is saved, so after a failure the next save sends only what is left
   */
  const save = async () => {
    saving = true;
    error = "";
    const steps: { send: () => Promise<Outcome<unknown>>; sent: () => void }[] = [];
    const file = picked;
    const description = text;
    const before = saved;
    // the text goes first, since the picture's write leaves the options at another revision than
    // the one it is made against
    if (before !== null && description !== before) {
      steps.push({
        send: async () =>
          // changed elsewhere while the save waited for its turn
          held === before
            ? writeFromPage(view, { [DESCRIPTION]: description })
            : { ok: false, error: changedText([DESCRIPTION]), status: 409 },
        sent: () => (saved = description)
      });
    }
    if (file) {
      steps.push({
        send: () => call(() => api.PUT("/api/v0/profile/picture", pictureUpload(file))),
        sent: () => {
          if (picked === file) picked = null;
        }
      });
    } else if (removed && profile?.hasPicture) {
      steps.push({
        send: () => call(() => api.DELETE("/api/v0/profile/picture")),
        sent: () => (removed = false)
      });
    } else if (removed) {
      // the picture was taken away elsewhere already
      removed = false;
    }
    // one turn for all of it, as the picture is an option too: a change of the interests made
    // meanwhile waits until the options are read again
    await inTurn(view, async () => {
      for (const { send, sent } of steps) {
        const outcome = await send();
        if (!outcome.ok) {
          error = outcome.error;
          break;
        }
        sent();
      }
      await Promise.all([ownProfile.loader.load(), view.load()]);
    });
    saving = false;
    if (!error) toast("Profile saved");
  };

  beforeNavigate(({ cancel, type }) => {
    if (dirty && type !== "leave" && !confirm("Leave without saving the profile?")) cancel();
  });
  $effect(() => {
    if (!dirty) return;
    const warn = (e: BeforeUnloadEvent) => e.preventDefault();
    window.addEventListener("beforeunload", warn);
    return () => window.removeEventListener("beforeunload", warn);
  });

  const me = $derived(users.get(name));
  $effect(() => {
    if (name) void users.load(name);
  });
</script>

{#if !admin}
  <Notice kind="info">Only administrators can change the profile</Notice>
{:else if view.data && !remote}
  <Notice kind="info">{pageNotice(view.data, null)}</Notice>
{/if}
<LoadError loader={ownProfile.loader} />

{#if !profile}
  <Skeleton class="h-80" />
{:else}
  <!-- a column never takes its content's width, so large text wraps rather than widens it. The
       public view comes first, for a phone; beside the editors it goes to the right -->
  <div class="grid grid-cols-[minmax(0,1fr)] items-start gap-section md:grid-cols-2">
    <div class="md:sticky md:top-gutter md:col-start-2 md:row-start-1">
      <Card title="What others see">
        <ProfileView
          {name}
          pictureUrl={shownPicture}
          src={pickedUrl}
          alt={pictureAlt}
          description={text}
          uploadSlots={profile.uploadSlots}
          freeUploadSlot={profile.freeUploadSlot}
          queueLength={profile.queueLength} />
        {#if shownLists.some(({ list }) => list.length)}
          <dl class="flex flex-col gap-1 text-xs">
            {#each shownLists as { title, list } (title)}
              {#if list.length}
                <div class="flex gap-inline">
                  <dt class="shrink-0 text-fg-muted">{title}</dt>
                  <dd class="min-w-0 wrap-anywhere">{list.join(", ")}</dd>
                </div>
              {/if}
            {/each}
          </dl>
        {/if}
        <div class="w-80 max-w-full rounded-card border bg-overlay p-3 shadow-raised">
          <UserCard
            {name}
            user={me}
            draft={{ description: text, src: pickedUrl, pictureUrl: shownPicture }} />
        </div>
      </Card>
    </div>

    <div class="flex min-w-0 flex-col gap-section md:col-start-1 md:row-start-1">
      <Card title="Picture and text">
        <PicturePicker
          {name}
          pictureUrl={shownPicture}
          src={pickedUrl}
          alt={pictureAlt}
          disabled={!canPicture}
          removable={!removed && (profile.hasPicture || !!picked)}
          onpick={pick}
          onrefuse={(reason) => (error = reason)}
          onremove={() => {
            picked = null;
            removed = profile.hasPicture;
          }} />
        {#if pictureEdit?.notice}<p class="text-xs text-fg-muted">{pictureEdit.notice}</p>{/if}
        <div class="flex flex-col gap-1">
          <label for="profile-text" class="text-xs font-medium text-fg-muted">
            {fieldOf("soulseek.description").label}
          </label>
          <TemplateText
            id="profile-text"
            class="min-h-48 text-sm"
            placeholder="Text shown to other users"
            bind:value={text}
            disabled={!canText} />
          <p class="flex justify-between gap-inline text-xs text-fg-muted">
            <span>{textEdit?.notice ?? ""}</span>
            <span class="shrink-0 tabular-nums">
              {plural([...text].length, "character", "characters")}
            </span>
          </p>
        </div>
        {#if error}<Notice kind="error">{error}</Notice>{/if}
        <div class="flex justify-end gap-inline">
          <Button variant="ghost" disabled={!dirty || saving} onclick={discard}>Discard</Button>
          <Button
            disabled={!dirty || saving || (!canText && !canPicture)}
            onclick={() => void save()}>
            Save
          </Button>
        </div>
      </Card>

      <Card title="Interests and dislikes" description={INTERESTS_HINT}>
        <InterestsEditor {interests} disabled={!canInterests} notice={interestsEdit?.notice} />
      </Card>

      <AccountCard {name} allowed={canPassword} notice={passwordNotice} fixedBy={passwordFixedBy} />
    </div>
  </div>
{/if}
