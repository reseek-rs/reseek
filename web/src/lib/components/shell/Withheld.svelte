<script lang="ts">
  import LockIcon from "@lucide/svelte/icons/lock";

  import { app } from "#lib/app.svelte.js";
  import Button from "#lib/components/ui/Button.svelte";
  import EmptyState from "#lib/components/ui/EmptyState.svelte";
  import { toast } from "#lib/feedback/toast.svelte.js";

  const signOut = async () => {
    const error = await app.signOut();
    if (error) toast(`Could not log out: ${error}`, "error");
  };
</script>

<!-- the session is kept and checked again every few seconds, so the app comes back by itself -->
<EmptyState
  icon={LockIcon}
  title="No access right now"
  description="This page comes back by itself once your access returns"
  tone="warning"
  role="alert">
  {#snippet action()}
    <div class="flex gap-inline">
      <Button variant="outline" onclick={() => void app.bootstrap()}>Check now</Button>
      <Button variant="outline" onclick={() => void signOut()}>Log out</Button>
    </div>
  {/snippet}
</EmptyState>
