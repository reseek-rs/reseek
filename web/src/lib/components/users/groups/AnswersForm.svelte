<script lang="ts">
  import Input from "#lib/components/ui/Input.svelte";
  import Segmented from "#lib/components/ui/Segmented.svelte";
  import Tooltip from "#lib/components/ui/Tooltip.svelte";
  import PicturePicker from "#lib/components/users/profile/PicturePicker.svelte";
  import TemplateText from "#lib/components/users/TemplateText.svelte";
  import { ownName } from "#lib/users/actions.js";
  import {
    ANSWER_FIELDS,
    type AnswerDraft,
    answerField,
    type AnswerKey,
    choiceLabel,
    CHOICES
  } from "#lib/users/answers.js";

  // what a group's members are told about our account, a choice for each setting and under it the
  // text, the picture or the number of a value of the group's own
  type Props = {
    /** the daemon's help for a setting */
    help: (key: AnswerKey) => string;
    draft: Record<AnswerKey, AnswerDraft>;
    /** the picture the group has now, null without one */
    pictureUrl: string | null;
    /** the picture picked and not saved yet, as the page shows it */
    pickedUrl: string | null;
    onpick: (file: File) => void;
    onrefuse: (reason: string) => void;
  };

  let { help, draft = $bindable(), pictureUrl, pickedUrl, onpick, onrefuse }: Props = $props();
</script>

{#each ANSWER_FIELDS as field (field.key)}
  {const described = $derived(answerField(field.key))}
  {const id = $derived(`answer-${field.key}`)}
  {const own = $derived(draft[field.key].choice === "own")}
  <div
    class="grid grid-cols-[minmax(0,1fr)] gap-x-4 gap-y-1.5 sm:grid-cols-[9rem_minmax(0,1fr)] sm:items-start">
    <!-- the choice carries the name for a screen reader, since a label can't point at it -->
    <Tooltip text={help(field.key)} dense spoken>
      {#snippet child({ props })}
        <span
          {...props}
          aria-hidden="true"
          class="flex min-h-control-sm w-fit cursor-help items-center text-xs font-medium text-fg-muted">
          {described.label}
        </span>
      {/snippet}
    </Tooltip>
    <div class="flex min-w-0 flex-col gap-2">
      <div class="flex flex-wrap items-center gap-inline">
        <Segmented
          size="sm"
          label={described.label}
          options={(["unset", ...CHOICES[field.kind]] as const).map((id) => ({
            id,
            label: choiceLabel(described, id)
          }))}
          bind:value={draft[field.key].choice} />
        {#if own && field.kind === "figure"}
          <Input
            {id}
            class="h-control-sm w-32 tabular-nums"
            inputmode="numeric"
            aria-label={`${described.label}, number`}
            bind:value={draft[field.key].text} />
        {/if}
      </div>
      {#if own && field.kind === "text"}
        <TemplateText
          {id}
          class="field-sizing-content max-h-64 min-h-20 text-sm"
          aria-label={described.label}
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
    </div>
  </div>
{/each}
