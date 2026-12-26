<script lang="ts" module>
  import { Tooltip } from "bits-ui";
  import type { Snippet } from "svelte";

  import { type Binding, keysSpoken, keysText } from "#lib/ui/keys.js";
  import { safeArea } from "#lib/ui/safearea.svelte.js";

  export type Side = "top" | "right" | "bottom" | "left";

  // the app has one tooltip, mounted once in the root layout. every Tooltip trigger tethers to it
  // and passes its text, its side and the keys it names as the payload
  export const tether = Tooltip.createTether<{
    text: string | Snippet;
    side: Side;
    keys?: Binding;
  }>();

  export { words };
</script>

<!-- a tooltip's words, as text or drawn by a snippet -->
{#snippet words(text: string | Snippet)}
  {#if typeof text === "function"}{@render text()}{:else}{text}{/if}
{/snippet}

<!-- bits-ui's default 700ms is slow for the collapsed sidebar, where the tooltip is the only label.
     Only a tooltip that waited out the delay grows in: one opened just after another closed
     shows at once, so moving along a toolbar reads its labels without waiting -->
<Tooltip.Provider delayDuration={200}>
  <!-- a click or a dialog moving focus opens no tooltip, so Escape reaches the dialog; keys still do -->
  <Tooltip.Root {tether} ignoreNonKeyboardFocus>
    {#snippet children({ payload })}
      <Tooltip.Portal>
        <!-- over every other layer by its own z: this one tooltip is put in the page as the app
             starts, so a dialog or a menu opened since comes after it and would cover it -->
        <Tooltip.Content
          side={payload?.side}
          sideOffset={4}
          collisionPadding={safeArea.padding(8)}
          class="z-60 max-w-[min(24rem,calc(100vw-1rem))] origin-(--bits-tooltip-content-transform-origin) rounded-control border bg-overlay px-2 py-1 text-xs wrap-anywhere whitespace-pre-line text-fg shadow-raised data-[state=closed]:animate-popover-out data-[state=delayed-open]:animate-popover-in">
          <!-- the keys are drawn as signs and read as words -->
          {#if payload}{@render words(payload.text)}{/if}{#if payload?.keys}
            {" "}<span aria-hidden="true">({keysText(payload.keys)})</span><span class="sr-only">
              {keysSpoken(payload.keys)}
            </span>
          {/if}
        </Tooltip.Content>
      </Tooltip.Portal>
    {/snippet}
  </Tooltip.Root>
</Tooltip.Provider>
