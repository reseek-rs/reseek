<script lang="ts">
  import { type ComponentProps, tick } from "svelte";

  import Disclosure from "#lib/components/ui/Disclosure.svelte";
  import Textarea from "#lib/components/ui/Textarea.svelte";
  import { VARIABLES, withVariable } from "#lib/users/answers.js";

  // a text told to other users, with the variables it can hold listed under it, each put in at
  // the caret by a click
  type Props = Omit<ComponentProps<typeof Textarea>, "value" | "ref"> & { value: string };

  let { value = $bindable(), disabled, ...rest }: Props = $props();

  let box = $state<HTMLTextAreaElement | null>(null);
  let open = $state(false);

  const insert = async (name: string) => {
    if (!box) return;
    const next = withVariable(value, name, box.selectionStart, box.selectionEnd);
    value = next.text;
    await tick();
    box.focus();
    box.setSelectionRange(next.caret, next.caret);
  };
</script>

<Textarea bind:value bind:ref={box} {disabled} {...rest} />
<div>
  <Disclosure bind:open trigger="w-fit text-xs text-fg-muted hover:text-fg">
    {#snippet label()}Variables{/snippet}
    <ul class="grid grid-cols-[minmax(0,1fr)] gap-x-4 gap-y-1 pt-1.5 text-xs sm:grid-cols-2">
      {#each Object.entries(VARIABLES) as [name, text] (name)}
        <li class="flex min-w-0 flex-col items-start">
          <button
            type="button"
            class="max-w-full rounded-badge font-mono wrap-anywhere text-accent hover:underline disabled:opacity-50"
            aria-label={`Insert ${name}`}
            {disabled}
            onclick={() => void insert(name)}>
            {`{{${name}}}`}
          </button>
          <span class="text-fg-muted">{text}</span>
        </li>
      {/each}
    </ul>
  </Disclosure>
</div>
