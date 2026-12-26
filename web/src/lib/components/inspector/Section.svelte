<script lang="ts">
  import type { Snippet } from "svelte";

  import Disclosure from "#lib/components/ui/Disclosure.svelte";
  import { inspectorPrefs, type SectionId } from "#lib/inspector/inspector.svelte.js";

  type Props = { id: SectionId; title: string; children: Snippet };

  let { id, title, children }: Props = $props();
</script>

<!-- a part of the inspector that folds, open or closed as it was last left on any file -->
<section class="border-t">
  <Disclosure
    bind:open={inspectorPrefs.sections[id]}
    level={3}
    trigger="px-4 py-2 font-medium transition-colors duration-(--motion-fast) hover:bg-hover"
    panel="text-sm">
    {#snippet label()}{title}{/snippet}
    <div class="px-4 pb-3">{@render children()}</div>
  </Disclosure>
</section>
