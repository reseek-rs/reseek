<script lang="ts">
  import Button from "#lib/components/ui/Button.svelte";
  import Input from "#lib/components/ui/Input.svelte";

  // a count a group can set: empty is not set, so a lower group's applies, and the button beside
  // the input is no limit, which the options hold as 0
  type Props = {
    id: string;
    /** the draft: empty, `0` for no limit, or the count as typed */
    value: string;
    /** what empty means, such as "Not set" */
    unset: string;
    /** what no limit is called, such as "Every slot" */
    none: string;
  };

  let { id, value = $bindable(), unset, none }: Props = $props();

  const unlimited = $derived(value.trim() === "0");
</script>

<!-- the button goes under the input where it would leave it too narrow to read -->
<div class="flex flex-wrap items-center gap-inline">
  <Input
    {id}
    class="min-w-0 grow basis-44 tabular-nums"
    inputmode="numeric"
    placeholder={unlimited ? none : unset}
    value={unlimited ? "" : value}
    oninput={(e) => (value = e.currentTarget.value)} />
  <Button
    variant="outline"
    size="sm"
    class={["shrink-0", unlimited && "border-accent/40 bg-accent-soft text-accent-soft-fg"]}
    aria-pressed={unlimited}
    onclick={() => (value = unlimited ? "" : "0")}>
    {none}
  </Button>
</div>
