<script lang="ts">
  import { DropdownMenu } from "bits-ui";
  import type { Snippet } from "svelte";

  import { holdListOf } from "#lib/lists/interaction.svelte.js";

  import { setAnchor } from "./anchor";
  import { ROW_MENU } from "./switch";

  // a menu that is only built once it is first opened: a long list's rows each have one, and
  // building a menu for every row as it scrolls into view costs more than the rest of the row.
  // The trigger is the caller's own button, which spreads `props`
  type Props = {
    trigger: Snippet<[{ props: Record<string, unknown> }]>;
    /** the menu's content, a Menu.Content */
    children: Snippet;
  };

  let { trigger, children }: Props = $props();

  let open = $state(false);
  /** whether it was ever opened, which keeps it built so its closing can play out */
  let built = $state(false);
  let anchor = $state<HTMLElement | null>(null);
  setAnchor(() => anchor);
  // the list the opener is in holds still while the menu is open, as for a name's menu
  $effect(() => (open ? holdListOf(anchor) : undefined));

  const opener = $derived({
    // a press on it while another menu is open goes on to it, see `switchOnPress`
    [ROW_MENU]: "",
    "aria-haspopup": "menu",
    "aria-expanded": open,
    // what a trigger of the menu's own says, which the row it is in keeps its look by
    "data-state": open ? "open" : "closed",
    "onclick": (e: MouseEvent) => {
      anchor = e.currentTarget as HTMLElement;
      built = true;
      open = !open;
    }
  });
</script>

{@render trigger({ props: opener })}
{#if built}
  <DropdownMenu.Root bind:open>
    {@render children()}
  </DropdownMenu.Root>
{/if}
