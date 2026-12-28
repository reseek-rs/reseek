<script lang="ts">
  import Input from "#lib/components/ui/Input.svelte";
  import Segmented from "#lib/components/ui/Segmented.svelte";
  import PicturePicker from "#lib/components/users/profile/PicturePicker.svelte";
  import TemplateText from "#lib/components/users/TemplateText.svelte";
  import { ownName } from "#lib/users/actions.js";
  import { ANSWER_FIELDS, type AnswerDraft, type AnswerKey } from "#lib/users/answers.js";

  // what a group's members are told about our account, a choice for each setting and under it the
  // text, the picture or the number of a value of the group's own
  type Props = {
    draft: Record<AnswerKey, AnswerDraft>;
    /** the setting can be left not set, so another group's or everyone's applies */
    unsettable: (key: AnswerKey) => boolean;
    /** why a setting can't be cleared here, null when it can */
    held: (key: AnswerKey) => string | null;
    /** the picture the group has now, null without one */
    pictureUrl: string | null;
    /** the picture picked and not saved yet, as the page shows it */
    pickedUrl: string | null;
    onpick: (file: File) => void;
    onrefuse: (reason: string) => void;
  };

  let {
    draft = $bindable(),
    unsettable,
    held,
    pictureUrl,
    pickedUrl,
    onpick,
    onrefuse
  }: Props = $props();
</script>

{#each ANSWER_FIELDS as field (field.key)}
  {const id = $derived(`answer-${field.key}`)}
  {const own = $derived(draft[field.key].choice === "own")}
  {const hint = $derived(held(field.key) ?? (own ? field.hint : undefined))}
  <div
    class="grid grid-cols-[minmax(0,1fr)] gap-x-4 gap-y-1.5 sm:grid-cols-[9rem_minmax(0,1fr)] sm:items-start">
    <!-- the choice carries the name for a screen reader, since a label can't point at it -->
    <span
      aria-hidden="true"
      class="flex min-h-control-sm items-center text-xs font-medium text-fg-muted">
      {field.label}
    </span>
    <div class="flex min-w-0 flex-col gap-2">
      <div class="flex flex-wrap items-center gap-inline">
        <Segmented
          size="sm"
          label={field.label}
          aria-describedby={hint ? `${id}-hint` : undefined}
          options={[
            ...(unsettable(field.key) ? [{ id: "unset" as const, label: "Not set" }] : []),
            ...field.choices
          ]}
          bind:value={draft[field.key].choice} />
        {#if own && field.kind === "figure"}
          <Input
            {id}
            class="h-control-sm w-32 tabular-nums"
            inputmode="numeric"
            aria-label={`${field.label}, number`}
            bind:value={draft[field.key].text} />
        {/if}
      </div>
      {#if own && field.kind === "text"}
        <TemplateText
          {id}
          class="field-sizing-content max-h-64 min-h-20 text-sm"
          aria-label={field.label}
          bind:value={draft[field.key].text} />
      {:else if own && field.kind === "picture"}
        <PicturePicker
          name={ownName() ?? ""}
          {pictureUrl}
          src={pickedUrl}
          alt="Group profile picture"
          disabled={false}
          removable={false}
          {onpick}
          {onrefuse}
          onremove={() => {}} />
      {/if}
      {#if hint}<p id={`${id}-hint`} class="text-xs text-pretty text-fg-muted">{hint}</p>{/if}
    </div>
  </div>
{/each}
