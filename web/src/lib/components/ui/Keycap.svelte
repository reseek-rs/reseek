<script lang="ts">
  import type { Snippet } from "svelte";

  // one key as its cap, or what a mouse does in its place ("Drag", "Shift+scroll")
  let { children }: { children: Snippet } = $props();
</script>

<kbd class="min-w-5 rounded-badge border bg-surface px-1 text-center font-sans text-xs text-fg">
  {@render children()}
</kbd>
