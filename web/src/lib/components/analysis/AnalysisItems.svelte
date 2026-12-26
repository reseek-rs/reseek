<script lang="ts">
  import type { Target } from "#lib/analysis/analysis.js";
  import { shown } from "#lib/analysis/shown.svelte.js";
  import * as Menu from "#lib/components/ui/menu/menu.js";
  import { FILE_ACTIONS as A } from "#lib/files/actions.js";

  // a file's way to its spectrogram, in a menu
  let { target, name }: { target: Target; name: string } = $props();
</script>

<Menu.Item onSelect={() => shown.open(target, name)}>
  <A.spectrogram.icon />{A.spectrogram.label}
</Menu.Item>
