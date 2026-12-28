<script lang="ts">
  import PlusIcon from "@lucide/svelte/icons/plus";
  import XIcon from "@lucide/svelte/icons/x";
  import { tick } from "svelte";

  import Badge from "#lib/components/ui/Badge.svelte";
  import Button from "#lib/components/ui/Button.svelte";
  import EmptyRow from "#lib/components/ui/EmptyRow.svelte";
  import Input from "#lib/components/ui/Input.svelte";
  import { type OwnInterests, type Side, sideLabel } from "#lib/users/interests.svelte.js";

  // what we like and dislike, two lists that save as they change, or are only shown when they
  // cannot be changed from here, with `notice` saying why. Adding something to one list takes it
  // off the other
  type Props = { interests: OwnInterests; disabled: boolean; notice?: string | null };
  let { interests, disabled, notice = null }: Props = $props();

  const typed = $state<Record<Side, string>>({ liked: "", hated: "" });
  const lists = $derived(interests.lists);

  const add = (e: SubmitEvent, side: Side) => {
    e.preventDefault();
    interests.add(side, typed[side]);
    typed[side] = "";
  };

  const boxes = $state<Record<Side, HTMLElement | null>>({ liked: null, hated: null });
  const inputs = $state<Record<Side, HTMLInputElement | null>>({ liked: null, hated: null });

  // the button pressed goes with its chip, so focus moves to the chip that took its place, the
  // one before it at the end of the list, or the box for adding when the list is empty
  const remove = async (side: Side, interest: string) => {
    const at = lists[side].indexOf(interest);
    interests.remove(side, interest);
    await tick();
    const left = boxes[side]?.querySelectorAll<HTMLButtonElement>("li button") ?? [];
    (left[Math.min(at, left.length - 1)] ?? inputs[side])?.focus();
  };
</script>

{#snippet list(side: Side, adding: string)}
  {const title = $derived(sideLabel(side))}
  <div bind:this={boxes[side]} class="flex min-w-0 flex-col gap-2">
    <h4 class="text-xs font-medium text-fg-muted">{title}</h4>
    {#if lists[side].length}
      <ul class="flex flex-wrap gap-1" aria-label={title}>
        {#each lists[side] as interest (interest)}
          <li class="min-w-0">
            <!-- a flex chip, so its text and remove button line up -->
            <Badge tone="outline" class="inline-flex items-center gap-1 whitespace-normal">
              <span class="min-w-0 wrap-anywhere">{interest}</span>
              {#if !disabled}
                <button
                  type="button"
                  class="shrink-0"
                  aria-label={`Remove ${interest}`}
                  onclick={() => void remove(side, interest)}>
                  <XIcon class="size-3" />
                </button>
              {/if}
            </Badge>
          </li>
        {/each}
      </ul>
    {:else if interests.known}
      <EmptyRow text="Nothing listed" class="p-0 text-left" />
    {/if}
    {#if !disabled}
      <form class="flex gap-inline" onsubmit={(e) => add(e, side)}>
        <Input
          bind:ref={inputs[side]}
          class="h-control-sm"
          placeholder={adding}
          aria-label={adding}
          maxlength={100}
          bind:value={typed[side]} />
        <Button
          icon="start"
          type="submit"
          variant="outline"
          size="sm"
          disabled={!typed[side].trim()}>
          <PlusIcon />Add
        </Button>
      </form>
    {/if}
  </div>
{/snippet}

<div class="grid grid-cols-[minmax(0,1fr)] gap-group sm:grid-cols-2">
  {@render list("liked", "Add interest")}
  {@render list("hated", "Add dislike")}
</div>
{#if notice}<p class="text-xs text-fg-muted">{notice}</p>{/if}
