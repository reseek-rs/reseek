<script lang="ts" generics="T extends string">
  import { RadioGroup } from "bits-ui";
  import type { Component } from "svelte";

  import { cn } from "#lib/ui/cn.js";

  import Thumb from "./Thumb.svelte";
  import Tooltip from "./Tooltip.svelte";

  type Option = { id: T; label: string } & (
    | { icon?: Component; iconOnly?: false }
    | {
        icon: Component;
        /** shows the icon alone, with the label as its tooltip and accessible name */
        iconOnly: true;
      }
  );

  // a choice of one among a few, all in view, on more lines where a large text size leaves no room
  // on one. The `sm` size stands beside `sm` buttons, at their height, and the chosen one keeps the
  // weight of the others, so none of them moves
  type Props = {
    "options": readonly Option[];
    "value": T;
    /** what is being chosen, for a screen reader */
    "label": string;
    "size"?: "xs" | "sm";
    "id"?: string;
    "aria-describedby"?: string;
    "disabled"?: boolean;
    "class"?: string;
  };

  let {
    options,
    value = $bindable(),
    label,
    size = "xs",
    disabled = false,
    class: className,
    ...rest
  }: Props = $props();

  /** the enabled option drawn at a point of the page, none between options or off the track */
  const optionAt = (track: HTMLElement, x: number, y: number) => {
    const item = document.elementFromPoint(x, y)?.closest<HTMLElement>("[data-value]:enabled");
    const option = options.find((o) => o.id === item?.dataset.value);
    return item && option && track.contains(item) ? { item, id: option.id } : undefined;
  };

  // the option under a held pointer becomes the value. The moves are heard on the window, as a
  // captured pointer would send a plain press's click to the track and past the option under it
  const drag = (e: PointerEvent & { currentTarget: HTMLElement }) => {
    if (!e.isPrimary || e.button !== 0) return;
    const track = e.currentTarget;
    // asked of the buttons, as a fieldset around the control disables them without the prop
    if (!track.querySelector(":enabled")) return;
    const pressed = optionAt(track, e.clientX, e.clientY)?.id;
    // a press that stays on its option is left to the click, so a swipe that scrolls the page
    // chooses nothing
    let dragging = false;
    const held = new AbortController();
    const { signal } = held;
    const move = (at: PointerEvent) => {
      if (at.pointerId !== e.pointerId) return;
      // the release never arrives when the browser's own menu takes it
      if (!(at.buttons & 1)) return held.abort();
      const over = optionAt(track, at.clientX, at.clientY);
      if (!over) return;
      dragging ||= over.id !== pressed;
      if (!dragging || over.id === value) return;
      value = over.id;
      // the arrow keys go on from the focused option
      if (track.contains(document.activeElement)) over.item.focus({ preventScroll: true });
    };
    const end = (at: PointerEvent) => {
      if (at.pointerId === e.pointerId) held.abort();
    };
    window.addEventListener("pointermove", move, { signal });
    window.addEventListener("pointerup", end, { signal });
    window.addEventListener("pointercancel", end, { signal });
  };
</script>

{#snippet item(option: Option, props: Record<string, unknown> = {})}
  <RadioGroup.Item
    {...props}
    value={option.id}
    aria-label={option.iconOnly ? option.label : undefined}
    class={[
      "relative z-1 flex items-center gap-1.5 rounded-badge px-2 text-fg-muted transition-colors duration-(--motion-fast) not-disabled:hover:text-fg disabled:opacity-50 data-[state=checked]:text-fg",
      size === "xs" ? "text-xs" : "text-sm"
    ]}>
    {#if option.icon}<option.icon class="size-3.5" />{/if}{#if !option.iconOnly}{option.label}{/if}
  </RadioGroup.Item>
{/snippet}

<!-- the arrows move to the next choice and take it, round the ends, as radio buttons do. The
     values bits-ui gives back are only the options' ids -->
<RadioGroup.Root
  bind:value={() => value, (v) => (value = v as T)}
  orientation="horizontal"
  loop
  {disabled}
  aria-label={label}
  onpointerdown={drag}
  class={cn(
    "relative inline-flex max-w-full touch-pan-y touch-pinch-zoom flex-wrap rounded-control border bg-surface-muted p-0.5 select-none",
    size === "sm" ? "min-h-control-sm" : "min-h-6.5",
    className
  )}
  {...rest}>
  <Thumb
    {value}
    class={[
      "rounded-badge bg-thumb shadow-xs inset-ring inset-ring-border",
      disabled && "opacity-50"
    ]} />
  {#each options as option (option.id)}
    {#if option.iconOnly}
      <!-- dense, as the group has one tab stop of its own -->
      <Tooltip text={option.label} dense>
        {#snippet child({ props })}{@render item(option, props)}{/snippet}
      </Tooltip>
    {:else}
      {@render item(option)}
    {/if}
  {/each}
</RadioGroup.Root>
