<script lang="ts" generics="V extends string">
  import ChevronDownIcon from "@lucide/svelte/icons/chevron-down";

  import Button from "#lib/components/ui/Button.svelte";
  import * as DropdownMenu from "#lib/components/ui/menu/menu.js";

  import { FILTERING } from "./tint";

  // a filter that picks any number of its options, for more than chips have room for: a button
  // naming it and how many are picked, opening a list of them to tick
  type Props = {
    /** what the options are, as the button reads: "Type" */
    label: string;
    options: { value: V; label: string }[];
    /** the options picked; none keeps every row */
    chosen: V[];
    onchosen: (chosen: V[]) => void;
  };

  let { label, options, chosen, onchosen }: Props = $props();

  const flip = (value: V) =>
    onchosen(chosen.includes(value) ? chosen.filter((v) => v !== value) : [...chosen, value]);
</script>

<DropdownMenu.Root>
  <DropdownMenu.Trigger>
    {#snippet child({ props })}
      <Button
        icon="end"
        {...props}
        variant="outline"
        size="sm"
        class={[chosen.length && FILTERING]}>
        {label}{#if chosen.length}{" "}<span class="tabular-nums">({chosen.length})</span>{/if}
        <ChevronDownIcon />
      </Button>
    {/snippet}
  </DropdownMenu.Trigger>
  <DropdownMenu.Content align="start" class="max-h-80 overflow-y-auto">
    {#each options as option (option.value)}
      <DropdownMenu.CheckboxItem
        closeOnSelect={false}
        checked={chosen.includes(option.value)}
        onCheckedChange={() => flip(option.value)}>
        {option.label}
      </DropdownMenu.CheckboxItem>
    {/each}
  </DropdownMenu.Content>
</DropdownMenu.Root>
