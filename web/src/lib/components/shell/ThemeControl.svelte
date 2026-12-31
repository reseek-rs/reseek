<script lang="ts">
  import MonitorIcon from "@lucide/svelte/icons/monitor";
  import MoonIcon from "@lucide/svelte/icons/moon";
  import SunIcon from "@lucide/svelte/icons/sun";
  import { setMode, userPrefersMode } from "mode-watcher";
  import { tick } from "svelte";

  import Segmented from "#lib/components/ui/Segmented.svelte";
  import Tooltip from "#lib/components/ui/Tooltip.svelte";
  import { crossFade } from "#lib/ui/motion.js";

  let { collapsed = false }: { collapsed?: boolean } = $props();

  const THEMES = {
    light: { label: "Light", icon: SunIcon, next: "dark" },
    dark: { label: "Dark", icon: MoonIcon, next: "system" },
    system: { label: "System", icon: MonitorIcon, next: "light" }
  } as const;
  const OPTIONS = (["light", "dark", "system"] as const).map((id) => ({
    id,
    label: THEMES[id].label,
    icon: THEMES[id].icon,
    iconOnly: true as const
  }));

  const chosen = $derived(THEMES[userPrefersMode.current]);
  const name = $derived(`Theme: ${chosen.label}`);

  type Theme = keyof typeof THEMES;
  const choose = (theme: Theme) =>
    void crossFade(async () => {
      setMode(theme);
      await tick();
    });
</script>

{#if collapsed}
  <Tooltip text={name} side="right">
    {#snippet child({ props })}
      <button
        {...props}
        type="button"
        class="nav-item"
        aria-label={name}
        onclick={() => choose(chosen.next)}>
        <chosen.icon class="size-4 shrink-0" />
      </button>
    {/snippet}
  </Tooltip>
{:else}
  <!-- a nav item's measures without its hover, since the row is no single target -->
  <div class="flex h-control items-center gap-2.5 px-2 text-sm whitespace-nowrap text-fg-muted">
    <chosen.icon class="size-4 shrink-0" />
    <span class="truncate">Theme</span>
    <Segmented
      options={OPTIONS}
      bind:value={() => userPrefersMode.current, choose}
      label="Theme"
      class="ml-auto shrink-0" />
  </div>
{/if}
