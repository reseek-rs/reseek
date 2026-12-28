<script lang="ts">
  import { untrack } from "svelte";

  import { api } from "#lib/api/client.js";
  import Field from "#lib/components/Field.svelte";
  import Form from "#lib/components/Form.svelte";
  import Button from "#lib/components/ui/Button.svelte";
  import Checkbox from "#lib/components/ui/Checkbox.svelte";
  import Dialog from "#lib/components/ui/Dialog.svelte";
  import Disclosure from "#lib/components/ui/Disclosure.svelte";
  import EmptyRow from "#lib/components/ui/EmptyRow.svelte";
  import Input from "#lib/components/ui/Input.svelte";
  import Notice from "#lib/components/ui/Notice.svelte";
  import Select from "#lib/components/ui/Select.svelte";
  import Tooltip from "#lib/components/ui/Tooltip.svelte";
  import { clearing } from "#lib/config/editability.js";
  import type { ConfigView } from "#lib/config/fields.js";
  import type { OptionKey } from "#lib/config/keys.js";
  import { valueAt } from "#lib/config/values.js";
  import { type Views, writeFromPage } from "#lib/config/write.js";
  import { toast } from "#lib/feedback/toast.svelte.js";
  import { listText } from "#lib/format.js";
  import { call } from "#lib/request.js";
  import { audienceText } from "#lib/system/shares.js";
  import { objectUrl } from "#lib/ui/objecturl.svelte.js";
  import {
    type AnswerKey,
    answerGroup,
    answerOption,
    type Answers,
    answersChange,
    answersDraft
  } from "#lib/users/answers.js";
  import { GROUP_COLORS, groupColor } from "#lib/users/colors.js";
  import { countriesIn, countriesOf, countryName } from "#lib/users/countries.js";
  import {
    alwaysSet,
    audienceOf,
    BLACKLISTED,
    BUDDIES,
    DEFAULT,
    groupOption,
    groupPatch,
    type GroupSummary,
    LEECHERS,
    nameProblem,
    notSetBy,
    ORDER,
    settingNames,
    STRATEGIES,
    type ThresholdKey,
    type Upload,
    UPLOAD_COUNTS,
    uploadDraft,
    uploadGroup,
    type UploadKey,
    uploadOf,
    USER_DEFINED,
    VISIBLE_TO,
    type VisibleTo,
    withHidden
  } from "#lib/users/groups.js";
  import { pictureUpload } from "#lib/users/picture.js";

  import AnswersForm from "./AnswersForm.svelte";
  import CountInput from "./CountInput.svelte";

  // one group's settings as a form: a user-defined group's name and color, the upload settings,
  // what its members are told, the leechers' thresholds and the shares the group sees. Each
  // setting a group leaves not set comes from a lower group, and for everyone from the global
  // transfer settings. The blocked users have only what they are told
  type Props = {
    /** the group, the blocked users among them, null for a new one */
    group: Pick<GroupSummary, "name" | "builtin" | "members"> | null;
    /** the options, read again once a save is written */
    views: Views & { data: ConfigView };
    /** the aliases of the shares there are, and of those the options name */
    aliases: string[];
    /** the names of the groups there are, which a new name can't take */
    taken: string[];
    onclose: () => void;
    onsaved: () => void;
  };

  let { group, views, aliases, taken, onclose, onsaved }: Props = $props();
  const view = $derived(views.data);

  // the form starts from the options as they were when it opened
  const start = untrack(() => {
    const name = group?.name ?? "";
    const own = !group || !group.builtin;
    const held = valueAt(view.values, own ? `${USER_DEFINED}.${name}` : `transfers.groups.${name}`);
    const upload = valueAt(held, "upload") as Upload | null | undefined;
    const answers = valueAt(held, "answers") as Answers | null | undefined;
    const visibleTo = (valueAt(view.values, VISIBLE_TO) ?? {}) as VisibleTo;
    const thresholds = (valueAt(view.values, "transfers.groups.leechers.thresholds") ?? {}) as {
      files?: number;
      directories?: number;
    };
    return {
      name,
      own,
      upload: upload ?? null,
      draft: uploadDraft(upload),
      answers: answers ?? null,
      told: answersDraft(answers),
      countries: countriesOf(held).join(", "),
      color: String(valueAt(view.values, `${USER_DEFINED}.${name}.color`) ?? GROUP_COLORS[0]),
      visibleTo,
      seen: aliases.filter((a) => audienceOf(visibleTo, a)?.includes(name)),
      files: String(thresholds.files ?? ""),
      directories: String(thresholds.directories ?? "")
    };
  });

  /** a user-defined group or a new one, whose name and color are ours */
  const own = start.own;
  /** the group's name when it is built in and has upload settings, which a file may hold */
  const builtin = own ? null : uploadGroup(start.name);
  /** everyone's settings, whose not set is the global transfer settings */
  const everyone = start.name === DEFAULT;
  /** the blocked users, who have no uploads to set and see no shares */
  const blocked = start.name === BLACKLISTED;
  /** the built-in group with answers of its own, each an option a file may hold */
  const toldGroup = own ? null : answerGroup(start.name);
  const title = blocked ? "Blocked users" : start.name ? `Group ${start.name}` : "New group";

  let name = $state(start.name);
  /** open from the start when a limit is set, so a set limit is never hidden */
  let limitsOpen = $state(UPLOAD_COUNTS.some((f) => f.limit && start.draft[f.key]));
  let color = $state(start.color);
  let draft = $state({ ...start.draft });
  let seen = $state([...start.seen]);
  let told = $state(start.told);
  let picked = $state<File | null>(null);
  const shownPick = objectUrl(() => picked);
  let countries = $state(start.countries);
  let files = $state(start.files);
  let directories = $state(start.directories);
  let error = $state("");
  let saving = $state(false);

  const problem = $derived(
    own && (!start.name || name !== start.name)
      ? nameProblem(
          name,
          taken.filter((t) => t !== start.name)
        )
      : null
  );
  /**
   * why a built-in group's setting can't be cleared here, for one a file holds; a user-defined
   * group is written whole, which clears what it leaves out
   */
  const held = (key: UploadKey | ThresholdKey) =>
    builtin && clearing(view, groupOption(builtin, key));
  /** why a built-in group's answer can't be cleared here, null when it can */
  const heldAnswer = (key: AnswerKey) => toldGroup && clearing(view, answerOption(toldGroup, key));
  /**
   * whether an answer can be left not set: not one a file holds, nor one with a default, which
   * is back once the option is cleared
   */
  const unsettable = (key: AnswerKey) =>
    !toldGroup ||
    (!heldAnswer(key) && (view.fields[answerOption(toldGroup, key)]?.default ?? null) === null);

  const codes = $derived(countriesIn(countries));
  const countryProblem = $derived("error" in codes ? codes.error : null);
  /** its members are the users of its countries, so no one is put in it and no share shown to it */
  const byCountry = $derived(own && !!countries.trim());
  /** the group can be shown shares only some groups see */
  const sees = $derived((own && !byCountry) || start.name === BUDDIES);
  const countriesHint = $derived.by(() => {
    if (countryProblem) return countryProblem;
    if (!byCountry || "error" in codes) return "Two-letter codes, for a group by country";
    const names = listText(codes.map(countryName));
    return valueAt(view.values, "users.country_database" satisfies OptionKey) === "off"
      ? `${names}. No one is in the group while the country database is off.`
      : names;
  });

  // the picture the group has now, whose URL only the daemon makes
  let pictureUrl = $state<string | null>(null);
  $effect(() => {
    if (start.told.picture.choice !== "own") return;
    void call(() =>
      api.GET("/api/v0/groups/{name}/answers", { params: { path: { name: start.name } } })
    ).then((outcome) => {
      if (!outcome.ok) return void (error = outcome.error);
      const { picture } = outcome.data;
      if (picture?.kind !== "file") return;
      pictureUrl = picture.url ?? null;
      if (!picture.url) error = "The picture's file can't be read, so no picture is sent";
    });
  });

  /** the label of a setting the form has emptied though a file holds it */
  const emptiedHeld = () => {
    const fields: { key: UploadKey | ThresholdKey; label: string; text: string }[] = [
      ...UPLOAD_COUNTS.map((f) => ({ key: f.key, label: f.label, text: draft[f.key] })),
      { key: "strategy", label: "Queue order", text: draft.strategy },
      ...(start.name === LEECHERS
        ? [
            { key: "files" as const, label: "Files", text: files },
            { key: "directories" as const, label: "Folders", text: directories }
          ]
        : [])
    ];
    return fields.find((f) => !f.text.trim() && held(f.key));
  };

  /** what an empty field means: a lower group's, or for everyone the global setting */
  const unset = (key: string) => {
    if (!everyone) return "Not set";
    const global = valueAt(view.values, `transfers.upload.${key}`);
    if (typeof global === "number" && global > 0) return `Global setting (${global})`;
    return `Global setting (${key === "slots" ? "every slot" : "no limit"})`;
  };

  /** the leechers' settings as drafted, for what they give buddies who share too little */
  const leeching = $derived.by(() => {
    if (start.name !== LEECHERS) return null;
    const parsed = uploadOf(draft);
    const names = "upload" in parsed ? settingNames(parsed.upload) : [];
    if (!names.length) return null;
    const order = (valueAt(view.values, ORDER) ?? []) as string[];
    if (order.indexOf(BUDDIES) > order.indexOf(LEECHERS))
      return "Buddies who share too little get all of these";
    const still = notSetBy(
      names,
      valueAt(view.values, `transfers.groups.${BUDDIES}.upload`) as Upload | null
    );
    return still.length ? `Buddies who share too little still get: ${still.join(", ")}` : null;
  });

  const save = async () => {
    if (problem) return void (error = problem);
    if ("error" in codes) return void (error = codes.error);
    const emptied = emptiedHeld();
    if (emptied) return void (error = `${emptied.label}: ${held(emptied.key)}`);
    const answers = answersChange(start.answers, told, !!picked);
    if ("error" in answers) return void (error = answers.error);
    const change = groupPatch(view.values, {
      from: start.name,
      own,
      name,
      color,
      countries: codes,
      answers: answers.changed,
      draft,
      started: start.draft,
      seen: sees ? seen : byCountry ? [] : null,
      thresholds:
        start.name === LEECHERS
          ? { files, directories, was: { files: start.files, directories: start.directories } }
          : undefined
    });
    if ("error" in change) return void (error = change.error);
    const writes = !!Object.keys(change.set).length || !!change.unset.length;
    if (!writes && !answers.picture) return onclose();
    saving = true;
    if (writes) {
      const outcome = await writeFromPage(views, change.set, change.unset);
      if (!outcome.ok) {
        saving = false;
        error = outcome.error;
        return;
      }
    }
    // the picture goes last, since a new or renamed group has to be there to take it
    if (answers.picture) {
      const params = { path: { name } };
      const file = picked;
      const outcome = await call(() =>
        answers.picture === "upload" && file
          ? api.PUT("/api/v0/groups/{name}/picture", { params, ...pictureUpload(file) })
          : api.DELETE("/api/v0/groups/{name}/picture", { params })
      );
      if (!outcome.ok) toast(`Could not save the picture: ${outcome.error}`, "error");
      await views.load();
    }
    // members stay in a group by its name, so they follow a renamed group
    if (start.name && name !== start.name && group?.members && !byCountry) {
      const moved = await call(() =>
        api.POST("/api/v0/groups/{name}/members/move", {
          params: { path: { name: start.name } },
          body: { to: name }
        })
      );
      if (!moved.ok) toast(`Could not move the members of ${start.name}: ${moved.error}`, "error");
    }
    saving = false;
    const done = blocked ? title : `Group ${name}`;
    toast(withHidden(`${done} ${start.name ? "saved" : "created"}`, change.hidden));
    onsaved();
    onclose();
  };

  const toggleShare = (alias: string, on: boolean) => {
    seen = on ? [...seen, alias] : seen.filter((a) => a !== alias);
  };
</script>

{#snippet uploadSettings()}
  <section class="flex flex-col gap-3">
    <h4 class="text-sm font-medium">Upload settings</h4>
    <div class="grid grid-cols-[minmax(0,1fr)] gap-3 sm:grid-cols-2">
      <Field label="Queue order" for="group-strategy" hint={held("strategy") ?? undefined}>
        <Select
          id="group-strategy"
          bind:value={draft.strategy}
          options={[
            ...(held("strategy") ? [] : [{ value: "", label: "Not set" }]),
            ...Object.entries(STRATEGIES).map(([value, label]) => ({ value, label }))
          ]} />
      </Field>
      {#each UPLOAD_COUNTS.filter((f) => !f.limit) as field (field.key)}
        <Field label={field.label} for={`group-${field.key}`} hint={held(field.key) ?? undefined}>
          <CountInput
            id={`group-${field.key}`}
            unset={unset(field.key)}
            none={field.key === "slots" ? "Every slot" : "No limit"}
            refused={field.refused}
            always={alwaysSet(start.name, field.key)}
            held={held(field.key)}
            bind:value={draft[field.key]} />
        </Field>
      {/each}
    </div>
    <Disclosure bind:open={limitsOpen} trigger="text-fg-muted hover:text-fg">
      {#snippet label()}Per-user limits{/snippet}
      <div class="grid grid-cols-[minmax(0,1fr)] gap-3 pt-3 sm:grid-cols-2">
        {#each UPLOAD_COUNTS.filter((f) => f.limit) as field (field.key)}
          <Field label={field.label} for={`group-${field.key}`} hint={held(field.key) ?? undefined}>
            <CountInput
              id={`group-${field.key}`}
              unset={unset(field.key)}
              none="No limit"
              held={held(field.key)}
              bind:value={draft[field.key]} />
          </Field>
        {/each}
      </div>
    </Disclosure>
    {#if leeching}<Notice kind="warning">{leeching}</Notice>{/if}
  </section>
{/snippet}

<Dialog
  bind:open={
    () => true,
    (o) => {
      if (!o && !saving) onclose();
    }
  }
  busy={saving}
  {title}
  class="w-[min(40rem,calc(100vw-2rem))]">
  <Form
    layout="stacked"
    id="group-form"
    class="flex flex-col gap-group"
    onsubmit={(e) => {
      e.preventDefault();
      void save();
    }}>
    {#if own}
      <div class="grid grid-cols-[minmax(0,1fr)] gap-group sm:grid-cols-2">
        <Field label="Name" for="group-name" hint={(name && problem) || undefined}>
          <!-- names are lower case words, so what is typed is written as one -->
          <Input
            id="group-name"
            class="font-mono"
            maxlength={32}
            autocomplete="off"
            spellcheck="false"
            aria-invalid={problem ? true : undefined}
            value={name}
            oninput={(e) => (name = e.currentTarget.value.toLowerCase().replace(/\s+/g, "-"))} />
        </Field>
        <Field label="Color">
          <div role="radiogroup" aria-label="Color" class="flex flex-wrap gap-1.5">
            {#each GROUP_COLORS as c (c)}
              <Tooltip text={c} dense>
                {#snippet child({ props })}
                  <button
                    {...props}
                    type="button"
                    role="radio"
                    aria-checked={color === c}
                    aria-label={c}
                    class={[
                      "size-6 rounded-full border-2 outline-offset-2",
                      color === c ? "border-fg" : "border-transparent"
                    ]}
                    style:background-color={groupColor(c)}
                    onclick={() => (color = c)}></button>
                {/snippet}
              </Tooltip>
            {/each}
          </div>
        </Field>
        <Field label="Countries" for="group-countries" hint={countriesHint}>
          <Input
            id="group-countries"
            class="font-mono"
            autocomplete="off"
            spellcheck="false"
            placeholder="SE, NO"
            aria-invalid={countryProblem ? true : undefined}
            aria-describedby="group-countries-hint"
            bind:value={countries} />
        </Field>
      </div>
    {/if}

    {#if !blocked}{@render uploadSettings()}{/if}

    {#if !everyone}
      <section class="flex flex-col gap-3" aria-labelledby="group-answers">
        <div class="flex flex-col gap-0.5">
          <h4 id="group-answers" class="text-sm font-medium">What they see</h4>
          <p class="text-xs text-pretty text-fg-muted">
            {blocked
              ? "Not set shows your profile and the real figures"
              : "Not set shows what a lower group sets, else your profile and the real figures. Only what is shown changes."}
          </p>
        </div>
        <AnswersForm
          bind:draft={told}
          {unsettable}
          held={heldAnswer}
          {pictureUrl}
          pickedUrl={shownPick.url}
          onpick={(file) => {
            error = "";
            picked = file;
          }}
          onrefuse={(reason) => (error = reason)} />
      </section>
    {/if}

    {#if start.name === LEECHERS}
      <section class="flex flex-col gap-3">
        <h4 class="text-sm font-medium">Leechers share fewer than</h4>
        <div class="grid grid-cols-[minmax(0,1fr)] gap-3 sm:grid-cols-2">
          <Field label="Files" for="group-files" hint={held("files") ?? undefined}>
            <Input
              id="group-files"
              class="tabular-nums"
              inputmode="numeric"
              aria-describedby={held("files") ? "group-files-hint" : undefined}
              bind:value={files} />
          </Field>
          <Field label="Folders" for="group-directories" hint={held("directories") ?? undefined}>
            <Input
              id="group-directories"
              class="tabular-nums"
              inputmode="numeric"
              aria-describedby={held("directories") ? "group-directories-hint" : undefined}
              bind:value={directories} />
          </Field>
        </div>
      </section>
    {/if}

    {#if sees}
      <section class="flex flex-col gap-2">
        <h4 class="text-sm font-medium">Shares</h4>
        {#each aliases as alias (alias)}
          {const audience = $derived(audienceOf(start.visibleTo, alias))}
          <label class="flex items-center gap-2 text-sm">
            <Checkbox
              checked={seen.includes(alias)}
              onCheckedChange={(on) => toggleShare(alias, on)} />
            <span class="min-w-0 truncate font-mono">{alias}</span>
            <span class="ml-auto shrink-0 text-xs text-fg-muted">{audienceText(audience)}</span>
          </label>
        {:else}
          <EmptyRow text="No shares" class="p-0 text-left" />
        {/each}
        {#if aliases.length}
          <p class="text-xs text-fg-muted">
            Ticking a share hides it from everyone outside its groups
          </p>
        {/if}
      </section>
    {/if}
  </Form>
  {#if error}<Notice kind="error">{error}</Notice>{/if}
  {#snippet footer()}
    <Button variant="ghost" disabled={saving} onclick={onclose}>Cancel</Button>
    <Button type="submit" form="group-form" disabled={saving || !!problem}>
      {start.name ? "Save" : "Create"}
    </Button>
  {/snippet}
</Dialog>
