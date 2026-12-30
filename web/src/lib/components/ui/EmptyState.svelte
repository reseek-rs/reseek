<script lang="ts">
  import type { Component, Snippet } from "svelte";

  import { cn } from "#lib/ui/cn.js";

  type Props = {
    icon?: Component;
    title: string;
    description?: string;
    action?: Snippet;
    /** what the region says: nothing to show, a failure, or something in the way */
    tone?: "neutral" | "danger" | "warning";
    /** `alert` for one that takes the place of what was there */
    role?: "alert";
    class?: string;
  };

  let {
    icon: Icon,
    title,
    description,
    action,
    tone = "neutral",
    role,
    class: className
  }: Props = $props();

  const tones = {
    neutral: ["bg-surface-muted", "text-fg-muted"],
    danger: ["bg-danger-soft", "text-danger-soft-fg"],
    warning: ["bg-warning-soft", "text-warning-soft-fg"]
  };
</script>

<div class={cn("flex flex-col items-center gap-2 px-6 py-10 text-center", className)} {role}>
  {#if Icon}
    <span class={["mb-1 flex size-10 items-center justify-center rounded-full", tones[tone][0]]}>
      <Icon class={["size-5", tones[tone][1]]} />
    </span>
  {/if}
  <p class="text-sm font-medium wrap-anywhere">{title}</p>
  {#if description}
    <p class="max-w-sm text-sm text-pretty wrap-anywhere text-fg-muted">{description}</p>
  {/if}
  {#if action}<div class="mt-2">{@render action()}</div>{/if}
</div>
