<script lang="ts">
  import LoaderCircleIcon from "@lucide/svelte/icons/loader-circle";

  import { cn } from "#lib/ui/cn.js";

  interface Props {
    /**
     * the words a screen reader hears. `null` beside text that already says it, where the
     * circle is then decoration
     */
    label?: string | null;
    class?: string;
  }

  // a turning circle for something under way
  let { label = "Loading", class: className }: Props = $props();
</script>

<span
  role={label === null ? undefined : "status"}
  aria-hidden={label === null ? true : undefined}
  data-spinner
  class={cn("inline-flex items-center text-fg-muted", className)}>
  <LoaderCircleIcon class="size-full animate-spin motion-reduce:animate-none" aria-hidden="true" />
  {#if label !== null}<span class="sr-only">{label}</span>{/if}
</span>
