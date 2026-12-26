<script lang="ts" generics="V extends string">
  import ChevronDownIcon from "@lucide/svelte/icons/chevron-down";

  import Button from "#lib/components/ui/Button.svelte";
  import * as DropdownMenu from "#lib/components/ui/menu/menu.js";
  import { formatCount } from "#lib/format.js";

  import { FILTERING } from "./tint";

  // a filter that picks any number of its options, for more than chips have room for: a button
  // naming it and how many are picked, opening a list of them to tick
  type Props = {
    /** what the options are, as the button reads: "Type" */
    label: string;
    /** `count` is how many rows the option stands for, shown beside it */
    options: { value: V; label: string; count?: number }[];
    /** the options picked; none keeps every row */
    chosen: V[];
    onchosen: (chosen: V[]) => void;
    /** at most one option is picked: another takes its place */
    single?: boolean;
  };

  let { label, options, chosen, onchosen, single = false }: Props = $props();

  const flip = (value: V) => {
    if (chosen.includes(value)) onchosen(chosen.filter((v) => v !== value));
    else onchosen(single ? [value] : [...chosen, value]);
  };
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
        <span class="flex flex-1 items-baseline justify-between gap-4">
          {option.label}
          {#if option.count !== undefined}
            <span class="text-fg-muted tabular-nums">{formatCount(option.count)}</span>
          {/if}
        </span>
      </DropdownMenu.CheckboxItem>
    {/each}
  </DropdownMenu.Content>
</DropdownMenu.Root>
