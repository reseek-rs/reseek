<script lang="ts">
  import Button from "#lib/components/ui/Button.svelte";
  import Textarea from "#lib/components/ui/Textarea.svelte";

  // a text an option can leave not set, or set to an empty one that means something of its own,
  // such as no profile text at all. Emptying the input leaves it not set, and the button beside
  // it sets the empty one
  type Props = {
    /** the text, null when it is not set */
    "value": string | null;
    /** what the empty text is called */
    "empty": string;
    /** what not set means, shown in the empty input */
    "placeholder"?: string;
    "disabled": boolean;
    "id"?: string;
    "aria-label"?: string;
    "aria-describedby"?: string;
    "aria-invalid"?: true;
  };

  let { value = $bindable(), empty, placeholder, disabled, ...rest }: Props = $props();

  const emptied = $derived(value === "");
</script>

<div class="flex min-w-0 flex-wrap items-start gap-inline">
  <Textarea
    class="field-sizing-content h-auto max-h-64 min-h-control min-w-0 grow basis-44 resize-none py-1.5"
    rows={1}
    placeholder={emptied ? empty : placeholder}
    bind:value={() => value ?? "", (text) => (value = text || null)}
    {disabled}
    {...rest} />
  <Button
    variant="outline"
    size="sm"
    class={["shrink-0", emptied && "border-accent/40 bg-accent-soft text-accent-soft-fg"]}
    aria-pressed={emptied}
    aria-label={rest["aria-label"] && `${empty} for ${rest["aria-label"]}`}
    {disabled}
    onclick={() => (value = emptied ? null : "")}>
    {empty}
  </Button>
</div>
