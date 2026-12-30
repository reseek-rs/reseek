<script lang="ts">
  import Button from "#lib/components/ui/Button.svelte";
  import Checkbox from "#lib/components/ui/Checkbox.svelte";
  import {
    ALSO_SCOPES,
    type BlockScope,
    CHAT_SCOPES,
    STOP_SCOPES
  } from "#lib/users/block.svelte.js";

  // what a block stops, ticked one by one, for a block of ours and for a group that blocks
  type Props = {
    /** the scopes ticked */
    scopes: BlockScope[];
    /** what the first set of scopes is called */
    legend: string;
  };
  let { scopes = $bindable(), legend }: Props = $props();

  const tick = (scope: BlockScope, on: boolean) => {
    scopes = on ? [...scopes, scope] : scopes.filter((s) => s !== scope);
  };

  const chatOnly = $derived(
    scopes.length === CHAT_SCOPES.length && CHAT_SCOPES.every((s) => scopes.includes(s))
  );
</script>

{#snippet scopeBox(scope: BlockScope, label: string)}
  <label class="flex items-center gap-2 text-sm">
    <Checkbox checked={scopes.includes(scope)} onCheckedChange={(on) => tick(scope, on)} />
    {label}
  </label>
{/snippet}

<fieldset class="flex flex-col gap-1.5">
  <legend class="mb-1 text-sm font-medium">{legend}</legend>
  {#each STOP_SCOPES as { scope, label } (scope)}
    {@render scopeBox(scope, label)}
  {/each}
  <Button
    variant="link"
    class="self-start text-xs"
    disabled={chatOnly}
    onclick={() => (scopes = [...CHAT_SCOPES])}>
    Only hide their messages
  </Button>
</fieldset>
<fieldset class="flex flex-col gap-1.5">
  <legend class="mb-1 text-sm font-medium">Also</legend>
  {#each ALSO_SCOPES as { scope, label } (scope)}
    {@render scopeBox(scope, label)}
  {/each}
</fieldset>
