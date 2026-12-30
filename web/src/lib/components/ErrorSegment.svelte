<script lang="ts">
  import TriangleAlertIcon from "@lucide/svelte/icons/triangle-alert";

  import Button from "#lib/components/ui/Button.svelte";
  import CopyIcon from "#lib/components/ui/CopyIcon.svelte";
  import EmptyState from "#lib/components/ui/EmptyState.svelte";
  import { CopyButton } from "#lib/feedback/clipboard.svelte.js";

  type Props = {
    caption: string;
    /** a second line under the caption */
    detail?: string;
    /** what the button does; reloads the page when not given */
    retry?: () => void;
    retryLabel?: string;
  };

  let { caption, detail, retry, retryLabel = "Reload" }: Props = $props();

  const copier = new CopyButton();
</script>

<!-- a failure that takes a whole region: what went wrong and a way to try again -->
<EmptyState
  icon={TriangleAlertIcon}
  title={caption}
  description={detail}
  tone="danger"
  role="alert">
  {#snippet action()}
    <div class="flex gap-inline">
      <Button variant="outline" onclick={() => (retry ? retry() : location.reload())}>
        {retryLabel}
      </Button>
      <Button
        icon="start"
        variant="outline"
        onclick={() => void copier.copy([caption, detail].filter(Boolean).join("\n"))}>
        <CopyIcon copied={copier.copied} />{copier.copied ? "Copied" : "Copy error"}
      </Button>
    </div>
  {/snippet}
</EmptyState>
