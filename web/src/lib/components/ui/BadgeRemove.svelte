<script lang="ts">
  import XIcon from "@lucide/svelte/icons/x";
  import type { HTMLButtonAttributes } from "svelte/elements";

  // the x at the end of a badge that takes what the badge names away. The badge is a flex box
  // (`inline-flex items-center gap-1`), so the x lines up with its text
  type Props = HTMLButtonAttributes & { label: string };

  let { label, ...rest }: Props = $props();
</script>

<button
  type="button"
  class="-mr-0.5 shrink-0 rounded-badge hover:bg-hover disabled:opacity-50"
  aria-label={label}
  {...rest}>
  <XIcon class="size-3" />
</button>
