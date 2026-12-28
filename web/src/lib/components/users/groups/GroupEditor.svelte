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
  import { helpText } from "#lib/config/help.js";
  import type { OptionKey } from "#lib/config/keys.js";
  import { columnOf, fieldOf, NOT_SET } from "#lib/config/sections.js";
  import { valueAt } from "#lib/config/values.js";
  import { inTurn, type Views, writeFromPage } from "#lib/config/write.js";
  import { toast } from "#lib/feedback/toast.svelte.js";
  import { capital, listText } from "#lib/format.js";
  import { call, type Outcome } from "#lib/request.js";
  import { audienceText } from "#lib/system/shares.js";
  import { objectUrl } from "#lib/ui/objecturl.svelte.js";
  import {
    type AnswerKey,
    answerGroup,
    answerOption,
    type Answers,
    answersChange,
    type AnswersChange,
    answersDraft
  } from "#lib/users/answers.js";
  import { GROUP_COLORS, groupColor } from "#lib/users/colors.js";
  import { countriesIn, countriesOf, countryName } from "#lib/users/countries.js";
  import {
    alwaysSet,
    audienceOf,
    BUDDIES,
    DEFAULT,
    type GroupForm,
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
    UPLOAD_KEYS,
    uploadDraft,
    type UploadField,
    uploadField,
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
  // transfer settings
  type Props = {
    /** the group, null for a new one */
    group: Pick<GroupSummary, "name" | "builtin" | "members"> | null;
    /** the options as they are now */
    view: ConfigView;
    /** the page's options, whose other writes a save waits for */
    views: Views;
    /** the aliases of the shares there are, and of those the options name */
    aliases: string[];
    /** the names of the groups there are, which a new name can't take */
    taken: string[];
    onclose: () => void;
    onsaved: () => void;
  };

  let { group, view, views, aliases, taken, onclose, onsaved }: Props = $props();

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
  /** the built-in group with answers of its own, each an option a file may hold */
  const toldGroup = own ? null : answerGroup(start.name);
  const title = start.name ? `Group ${start.name}` : "New group";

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
  /** whether an answer can be left not set, as one a file holds can't */
  const unsettable = (key: AnswerKey) => !heldAnswer(key);

  const codes = $derived(countriesIn(countries));
  const countryProblem = $derived("error" in codes ? codes.error : null);
  /** its members are the users of its countries, so no one is put in it and no share shown to it */
  const byCountry = $derived(own && !!countries.trim());
  /** the group can be shown shares only some groups see */
  const sees = $derived((own && !byCountry) || start.name === BUDDIES);
  const countriesHint = $derived.by(() => {
    if (countryProblem) return countryProblem;
    if (!byCountry || "error" in codes) return undefined;
    const names = listText(codes.map(countryName));
    return valueAt(view.values, "users.country_database" satisfies OptionKey) === "off"
      ? `${names}. The country database is off, so the group has no members.`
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

  const labelOf = (key: UploadKey) => uploadField(start.name, key).label;
  const thresholdLabel = (key: ThresholdKey) => fieldOf(groupOption(LEECHERS, key)).label;
  const colorLabel = columnOf(USER_DEFINED, "color").label;

  /** the label of a setting the form has emptied though a file holds it */
  const emptiedHeld = () => {
    const fields: { key: UploadKey | ThresholdKey; label: string; text: string }[] = [
      ...UPLOAD_KEYS.map((key) => ({ key, label: labelOf(key), text: draft[key] })),
      ...(start.name === LEECHERS
        ? [
            { key: "files" as const, label: thresholdLabel("files"), text: files },
            { key: "directories" as const, label: thresholdLabel("directories"), text: directories }
          ]
        : [])
    ];
    return fields.find((f) => !f.text.trim() && held(f.key));
  };

  /** what an empty setting means */
  const unset = (key: UploadKey) => capital(uploadField(start.name, key).placeholder ?? NOT_SET);
  /** what an empty count means, with the global setting's own value for everyone */
  const unsetCount = (key: UploadField["key"]) => {
    if (!everyone) return unset(key);
    const option = `transfers.upload.${key}` as const;
    const global = valueAt(view.values, option);
    return `${unset(key)} (${global || fieldOf(option).placeholder})`;
  };
  /** what a count of 0 is called */
  const none = (field: UploadField) =>
    field.key === "slots"
      ? field.none
      : capital(fieldOf(`transfers.upload.${field.key}`).placeholder ?? NOT_SET);

  /** the daemon's help for a setting of what members are told */
  const answerHelp = (key: AnswerKey) =>
    helpText(
      (toldGroup
        ? view.fields[answerOption(toldGroup, key)]
        : view.fields[USER_DEFINED].entries.find((e) => e.key === `answers.${key}`)
      )?.doc ?? ""
    );

  /** the leechers' settings as drafted, for what they give buddies who share too little */
  const leeching = $derived.by(() => {
    if (start.name !== LEECHERS) return null;
    const parsed = uploadOf(start.name, draft);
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

  /**
   * Writes what `form` changes of the options as they are now, then its picture, `file` for one
   * picked, then moves the members of a `renamed` group. Answers with the shares the change shows
   * to no one, or null when there was nothing to write
   */
  const write = async (
    form: GroupForm,
    picture: AnswersChange["picture"],
    file: File | null,
    renamed: boolean
  ): Promise<Outcome<{ hidden: string[] } | null>> => {
    const change = groupPatch(views.data?.values, form);
    if ("error" in change) return { ok: false, error: change.error, status: 0 };
    const writes = !!Object.keys(change.set).length || !!change.unset.length;
    if (!writes && !picture) return { ok: true, data: null };
    if (writes) {
      const outcome = await writeFromPage(views, change.set, change.unset);
      if (!outcome.ok) return outcome;
    }
    // the picture goes last, since a new or renamed group has to be there to take it
    if (picture) {
      const params = { path: { name: form.name } };
      const outcome = await call(() =>
        picture === "upload" && file
          ? api.PUT("/api/v0/groups/{name}/picture", { params, ...pictureUpload(file) })
          : api.DELETE("/api/v0/groups/{name}/picture", { params })
      );
      if (!outcome.ok) toast(`Could not save the picture: ${outcome.error}`, "error");
      await views.load();
    }
    // members stay in a group by its name, so they follow a renamed group
    if (renamed) {
      const moved = await call(() =>
        api.POST("/api/v0/groups/{name}/members/move", {
          params: { path: { name: form.from } },
          body: { to: form.name }
        })
      );
      if (!moved.ok) toast(`Could not move the members of ${form.from}: ${moved.error}`, "error");
    }
    return { ok: true, data: { hidden: change.hidden } };
  };

  const save = async () => {
    if (problem) return void (error = problem);
    if ("error" in codes) return void (error = codes.error);
    const emptied = emptiedHeld();
    if (emptied) return void (error = `${emptied.label}: ${held(emptied.key)}`);
    const answers = answersChange(start.name, start.answers, told, !!picked);
    if ("error" in answers) return void (error = answers.error);
    const form: GroupForm = {
      from: start.name,
      own,
      name,
      color,
      countries: codes,
      answers: answers.changed,
      draft: { ...draft },
      started: start.draft,
      seen: sees ? seen : byCountry ? [] : null,
      thresholds:
        start.name === LEECHERS
          ? { files, directories, was: { files: start.files, directories: start.directories } }
          : undefined
    };
    const file = picked;
    const renamed = !!start.name && name !== start.name && !!group?.members && !byCountry;
    saving = true;
    const outcome = await inTurn(views, () => write(form, answers.picture, file, renamed));
    saving = false;
    if (!outcome.ok) return void (error = outcome.error);
    if (outcome.data) {
      toast(
        withHidden(`Group ${form.name} ${form.from ? "saved" : "created"}`, outcome.data.hidden)
      );
      onsaved();
    }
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
      <Field label={labelOf("strategy")} for="group-strategy" hint={held("strategy") ?? undefined}>
        <Select
          id="group-strategy"
          bind:value={draft.strategy}
          options={[
            ...(held("strategy") ? [] : [{ value: "", label: unset("strategy") }]),
            ...Object.entries(STRATEGIES).map(([value, label]) => ({ value, label }))
          ]} />
      </Field>
      {#each UPLOAD_COUNTS.filter((f) => !f.limit) as field (field.key)}
        <Field
          label={labelOf(field.key)}
          for={`group-${field.key}`}
          hint={held(field.key) ?? undefined}>
          <CountInput
            id={`group-${field.key}`}
            unset={unsetCount(field.key)}
            none={none(field)}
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
          <Field
            label={labelOf(field.key)}
            for={`group-${field.key}`}
            hint={held(field.key) ?? undefined}>
            <CountInput
              id={`group-${field.key}`}
              unset={unsetCount(field.key)}
              none={none(field)}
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
        <Field label={colorLabel}>
          <div role="radiogroup" aria-label={colorLabel} class="flex flex-wrap gap-1.5">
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
        <Field
          label={columnOf(USER_DEFINED, "countries").label}
          for="group-countries"
          hint={countriesHint}>
          <Input
            id="group-countries"
            class="font-mono"
            autocomplete="off"
            spellcheck="false"
            placeholder="SE, NO"
            aria-invalid={countryProblem ? true : undefined}
            aria-describedby={countriesHint ? "group-countries-hint" : undefined}
            bind:value={countries} />
        </Field>
      </div>
    {/if}

    {@render uploadSettings()}

    {#if !everyone}
      <section class="flex flex-col gap-3" aria-labelledby="group-answers">
        <div class="flex flex-col gap-0.5">
          <h4 id="group-answers" class="text-sm font-medium">Response overrides</h4>
          <p class="text-xs text-pretty text-fg-muted">
            Shown to members in place of your profile and the real figures
          </p>
        </div>
        <AnswersForm
          group={start.name}
          help={answerHelp}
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
        <h4 class="text-sm font-medium">Thresholds</h4>
        <div class="grid grid-cols-[minmax(0,1fr)] gap-3 sm:grid-cols-2">
          <Field
            label={thresholdLabel("files")}
            for="group-files"
            hint={held("files") ?? undefined}>
            <Input
              id="group-files"
              class="tabular-nums"
              inputmode="numeric"
              aria-describedby={held("files") ? "group-files-hint" : undefined}
              bind:value={files} />
          </Field>
          <Field
            label={thresholdLabel("directories")}
            for="group-directories"
            hint={held("directories") ?? undefined}>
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
