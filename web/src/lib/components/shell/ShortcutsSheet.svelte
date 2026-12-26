<script lang="ts">
  import { page } from "$app/state";

  import Dialog from "#lib/components/ui/Dialog.svelte";
  import * as Filter from "#lib/components/ui/filter/filter.js";
  import Keys from "#lib/components/ui/Keys.svelte";
  import { typedFilter } from "#lib/lists/filtered.js";
  import { inList } from "#lib/lists/list.svelte.js";
  import { matcher } from "#lib/lists/match.js";
  import { route } from "#lib/nav.js";
  import { shortcuts } from "#lib/shell/shortcuts.svelte.js";
  import { APP, SHEET } from "#lib/ui/bindings.js";
  import { isPressed, keepsKey, keysText, layerOpen } from "#lib/ui/keys.js";

  let filter = $state("");
  const path = $derived(route(page.url).path);

  const SHORTCUTS = ["shortcut", "shortcuts"] as const;
  const total = SHEET.reduce((n, g) => n + g.bindings.length, 0);

  // the groups of the screen in view come first; a binding is found by what it does and its
  // keys, in both spellings
  const shown = $derived.by(() => {
    const match = matcher(filter);
    return SHEET.toSorted((a, b) => Number(!!b.here?.(path)) - Number(!!a.here?.(path)))
      .map((g) => ({
        ...g,
        bindings: g.bindings.filter((b) =>
          match(b.label, b.typed, keysText(b, true), keysText(b, false))
        )
      }))
      .filter((g) => g.bindings.length);
  });
  const filters = $derived(typedFilter(filter, () => (filter = "")));
  let box = $state<HTMLInputElement | null>(null);

  // a list reads `?` as the start of a row's name; a field, a menu or a dialog keeps it too
  const keydown = (e: KeyboardEvent) => {
    if (!isPressed(APP.shortcuts, e) || keepsKey(e) || inList(e.target) || layerOpen()) return;
    e.preventDefault();
    shortcuts.show(document.activeElement);
  };
</script>

<svelte:window onkeydown={keydown} />

<Dialog
  bind:open={
    () => shortcuts.open,
    (open) => {
      shortcuts.open = open;
      // each opening starts with every key, as the palette starts with an empty query
      if (!open) filter = "";
    }
  }
  title="Keyboard shortcuts"
  returnTo={() => shortcuts.from}
  class="w-[min(48rem,calc(100vw-2rem))]">
  <Filter.Text bind:value={filter} bind:ref={box} noun={SHORTCUTS} class="w-full" />
  {#if shown.length}
    <div class="gap-section md:columns-2">
      {#each shown as g (g.title)}
        {const id = $derived(`keys-${g.title.toLowerCase().replaceAll(" ", "-")}`)}
        <section class="mb-group break-inside-avoid" aria-labelledby={id}>
          <h3 {id} class="pb-1 text-xs font-medium text-fg-muted">{g.title}</h3>
          <dl class="flex flex-col">
            {#each g.bindings as b (b.label)}
              <div
                class="flex items-start justify-between gap-inline border-b py-1.5 last:border-b-0">
                <dt class="text-sm">{b.label}</dt>
                <dd class="shrink-0 text-right text-xs text-fg-muted">
                  <Keys binding={b} class="justify-end" />
                </dd>
              </div>
            {/each}
          </dl>
        </section>
      {/each}
    </div>
  {:else}
    <Filter.Empty {filters} {total} noun={SHORTCUTS} refocus={() => box?.focus()} />
  {/if}
</Dialog>
