<script lang="ts">
  import ArrowDownIcon from "@lucide/svelte/icons/arrow-down";
  import ArrowUpIcon from "@lucide/svelte/icons/arrow-up";
  import ArrowUpDownIcon from "@lucide/svelte/icons/arrow-up-down";
  import type { ComponentProps, Snippet } from "svelte";

  import Button from "#lib/components/ui/Button.svelte";
  import * as Menu from "#lib/components/ui/menu/menu.js";

  import SortItems from "./SortItems.svelte";

  // a list's Sort menu, its button naming the sort now
  type Props = ComponentProps<typeof SortItems> & {
    disabled?: boolean;
    /** items under the sorts, such as one that resets the view */
    children?: Snippet;
  };

  let { options, sort, onsort, directed = true, disabled, children }: Props = $props();

  const label = $derived(sort ? (options.find((o) => o.id === sort.id)?.label ?? sort.id) : null);
  const Icon = $derived(
    directed && sort?.dir ? (sort.dir === "asc" ? ArrowUpIcon : ArrowDownIcon) : ArrowUpDownIcon
  );
</script>

<Menu.Root>
  <Menu.Trigger {disabled}>
    {#snippet child({ props })}
      <Button icon="start" {...props} variant="outline" size="sm">
        <Icon />{label ? `Sort: ${label}` : "Sort"}
      </Button>
    {/snippet}
  </Menu.Trigger>
  <Menu.Content align="start" class="min-w-48">
    <SortItems {options} {sort} {onsort} {directed} />
    {#if children}
      <Menu.Separator />
      {@render children()}
    {/if}
  </Menu.Content>
</Menu.Root>
