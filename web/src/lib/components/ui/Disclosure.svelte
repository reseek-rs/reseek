<script lang="ts">
  import type { Snippet } from "svelte";

  import { cn } from "#lib/ui/cn.js";
  import { disclose } from "#lib/ui/motion.js";

  import Chevron from "./Chevron.svelte";

  type Props = {
    open: boolean;
    /** what the button says, after its chevron */
    label: Snippet;
    /** the heading the button is, where the page's outline should name it */
    level?: 3 | 4;
    /** the button's own classes */
    trigger?: string;
    /** the classes of what it shows while open */
    panel?: string;
    children: Snippet;
  };

  let { open = $bindable(), label, level, trigger, panel, children }: Props = $props();
</script>

{#snippet button()}
  <button
    type="button"
    class={cn("flex w-full items-center gap-1.5 text-left text-sm", trigger)}
    aria-expanded={open}
    onclick={() => (open = !open)}>
    <Chevron {open} class="text-fg-muted" />
    {@render label()}
  </button>
{/snippet}

<!-- a part that folds: its content is on the page only while it is open -->
{#if level}
  <svelte:element this={`h${level}`}>{@render button()}</svelte:element>
{:else}
  {@render button()}
{/if}
{#if open}
  <div class={panel} transition:disclose>{@render children()}</div>
{/if}
