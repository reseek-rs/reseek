<script lang="ts">
  import Button from "#lib/components/ui/Button.svelte";
  import Input from "#lib/components/ui/Input.svelte";
  import Tooltip from "#lib/components/ui/Tooltip.svelte";
  import { NO_SLOTS } from "#lib/users/groups.js";

  // a count a group can set: empty is not set, so a lower group's applies, and the buttons beside
  // the input are the values said in words: no limit, which the options hold as 0, and for the
  // slots no uploads. A count that is `always` set has no empty: there it is no limit too
  type Props = {
    id: string;
    /** the draft: empty, `0` for no limit, `NO_SLOTS` for no uploads, or the count as typed */
    value: string;
    /** what empty means, such as "Not set" */
    unset: string;
    /** what no limit is called, such as "Every slot" */
    none: string;
    /** what `NO_SLOTS` is called, for a count that takes it */
    refused?: string;
    always?: boolean;
    /**
     * why the count can't be emptied here, as for one a file sets; the field's hint says it, and
     * a pressed button keeps its value
     */
    held?: string | null;
  };

  let {
    id,
    value = $bindable(),
    unset,
    none,
    refused,
    always = false,
    held = null
  }: Props = $props();

  const emptied = $derived(always ? "0" : "");
  const words = $derived([
    { value: "0", label: none },
    ...(refused ? [{ value: NO_SLOTS, label: refused }] : [])
  ]);
  const word = $derived(words.find((w) => w.value === (value.trim() || emptied)));
</script>

<!-- the buttons go under the input together where both would leave it too narrow to read -->
<div class="flex flex-wrap items-center gap-inline">
  <Input
    {id}
    class="min-w-0 grow basis-44 tabular-nums"
    inputmode="numeric"
    placeholder={word?.label ?? unset}
    value={word ? "" : value}
    aria-describedby={held ? `${id}-hint` : undefined}
    oninput={(e) => (value = e.currentTarget.value || emptied)} />
  <div class="flex shrink-0 gap-inline">
    {#each words as w (w.value)}
      {const pressed = $derived(w === word)}
      <!-- pressed again it would empty the count, which `held` refuses -->
      {const stuck = $derived(pressed && !always && !!held)}
      <Tooltip text={(stuck && held) || undefined}>
        {#snippet child({ props })}
          <Button
            {...props}
            variant="outline"
            size="sm"
            class={["shrink-0", pressed && "border-accent/40 bg-accent-soft text-accent-soft-fg"]}
            aria-pressed={pressed}
            aria-disabled={stuck || undefined}
            onclick={() => (value = pressed ? emptied : w.value)}>
            {w.label}
          </Button>
        {/snippet}
      </Tooltip>
    {/each}
  </div>
</div>
