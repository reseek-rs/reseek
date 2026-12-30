<script lang="ts">
  import type { HTMLAttributes, HTMLButtonAttributes } from "svelte/elements";

  import { cn } from "#lib/ui/cn.js";

  /** what any element takes, its handlers given the element as a button or a link has it */
  type Shared = HTMLAttributes<HTMLElement>;

  type Props = Omit<Shared, "onclick"> &
    Omit<HTMLButtonAttributes, keyof Shared> & {
      /** a click, on the button or on the link it renders with `href` */
      onclick?: (e: MouseEvent & { currentTarget: HTMLElement }) => void;
      variant?: "primary" | "secondary" | "outline" | "ghost" | "danger" | "link";
      size?: "default" | "sm" | "icon" | "icon-sm";
      /** the side of the label an icon sits on, which tightens the padding there */
      icon?: "start" | "end" | "both";
      /** renders a link that looks like the button, for navigation */
      href?: string;
      /** with `href`, saves what the link points at under this name */
      download?: string;
      /** with `href`, where the link opens and how it relates, as on a link */
      target?: string;
      rel?: string;
    };

  let {
    variant = "primary",
    size = "default",
    icon,
    type = "button",
    href,
    class: className,
    children,
    onclick,
    ...rest
  }: Props = $props();

  // aria-disabled keeps the button focusable, so a tooltip can give the reason, and does nothing
  const unusable = $derived(rest["aria-disabled"] === true || rest["aria-disabled"] === "true");

  const variants = {
    primary:
      "border-transparent bg-accent text-accent-fg shadow-xs usable:hover:bg-accent-hover usable:active:bg-accent-press",
    secondary:
      "border-transparent bg-surface-muted text-fg usable:hover:bg-hover usable:active:bg-press",
    outline:
      "border-input bg-surface text-fg shadow-xs usable:hover:bg-hover usable:active:bg-press",
    ghost: "border-transparent text-fg usable:hover:bg-hover usable:active:bg-press",
    danger:
      "border-transparent bg-danger text-danger-fg usable:hover:bg-danger-hover usable:active:bg-danger-press",
    link: "text-accent underline-offset-2 usable:hover:underline"
  };

  const sizes = {
    "default": "h-control px-3 text-sm",
    "sm": "h-control-sm px-2.5 text-sm",
    "icon": "size-control",
    "icon-sm": "size-control-sm"
  };

  // an icon carries its own whitespace, so it sits closer to the edge than text does. The side
  // is the caller's to say, since css cannot tell a label of bare text from no label. The pull
  // is on the icon, so one that is hidden pulls nothing
  const START = "[&>:is(svg,[data-spinner]):first-child]:-ml-0.5";
  const END = "[&>:is(svg,[data-spinner]):last-child]:-mr-0.5";
  const icons = { start: START, end: END, both: `${START} ${END}` };

  // link buttons sit inside a line of text, so they take its size instead of a control height.
  // usable rather than enabled, since a link never matches :enabled. Every other variant has a
  // border, clear where it doesn't show, so a toggle between two keeps its width
  const look = $derived(
    cn(
      "inline-flex shrink-0 items-center justify-center gap-1.5 rounded-control font-medium whitespace-nowrap transition-[color,background-color,border-color,opacity,scale] duration-(--motion-fast) ease-out-soft usable:active:scale-[0.97] unusable:opacity-50 [&_svg]:pointer-events-none [&_svg]:shrink-0 [&_svg:not([class*='size-'])]:size-4",
      variants[variant],
      variant !== "link" && ["border", sizes[size], icon && icons[icon]],
      className
    )
  );
  const click = (e: MouseEvent & { currentTarget: HTMLElement }) => {
    if (unusable) return e.preventDefault();
    onclick?.(e);
  };
</script>

<!-- the two tags written out: a list mounts a button per row, and an element whose tag is
     worked out as it mounts costs more than one the template names -->
{#if href}
  <a {href} class={look} data-label {...rest} onclick={click}>
    {@render children?.()}
  </a>
{:else}
  <button {type} class={look} data-label {...rest} onclick={click}>
    {@render children?.()}
  </button>
{/if}
