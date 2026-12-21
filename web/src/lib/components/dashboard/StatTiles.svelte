<script lang="ts">
  import ArrowDownIcon from "@lucide/svelte/icons/arrow-down";
  import ArrowUpIcon from "@lucide/svelte/icons/arrow-up";
  import ChartPieIcon from "@lucide/svelte/icons/chart-pie";
  import UserIcon from "@lucide/svelte/icons/user";
  import type { Component } from "svelte";

  import type { Schemas } from "#lib/api/client.js";
  import Tooltip from "#lib/components/ui/Tooltip.svelte";
  import { ratioTone, tiles } from "#lib/dashboard/reports.js";
  import { formatBytes, formatCount, NONE, plural } from "#lib/format.js";
  import { href } from "#lib/nav.js";

  // what the range moved: bytes and files each way, the share ratio and the peers
  let { summary }: { summary: Schemas["SummaryReport"] } = $props();

  const t = $derived(tiles(summary));
  const tone = $derived(ratioTone(t.ratio));
  /** a size as its number and its unit, to one decimal */
  const split = (bytes: number) => formatBytes(bytes, 1).split(" ") as [string, string];
  const down = $derived(split(t.downloaded));
  const up = $derived(split(t.uploaded));
  /** a count of seven digits or more is too wide for a phone's tile, so it reads "1.3M" */
  const COMPACT = new Intl.NumberFormat(undefined, {
    notation: "compact",
    maximumFractionDigits: 1
  });
  const peers = $derived(
    t.peers >= 1_000_000
      ? { value: COMPACT.format(t.peers), exact: formatCount(t.peers) }
      : { value: formatCount(t.peers) }
  );
  const TONES = {
    muted: "text-fg-muted",
    success: "text-success-text",
    warning: "text-warning-text",
    danger: "text-danger"
  };
</script>

{#snippet tile(
  Icon: Component,
  stat: {
    icon?: string;
    label: string;
    value: string;
    unit?: string;
    tone?: string;
    note?: string;
    /** the whole figure, where the value shortens it */
    exact?: string;
  },
  to: string
)}
  <Tooltip text={stat.exact}>
    {#snippet child({ props })}
      <a
        {...props}
        href={href(to)}
        class="group flex min-w-0 flex-col gap-1.5 p-4 transition-colors duration-(--motion-fast) hover:bg-hover">
        <span class="flex items-center gap-1.5 text-xs text-fg-muted group-hover:text-fg">
          <Icon class={["size-3.5", stat.icon]} />{stat.label}
        </span>
        <span
          class={[
            "flex items-baseline gap-1 text-3xl font-semibold tracking-tight tabular-nums",
            stat.tone
          ]}>
          {stat.value}{#if stat.unit}<span class="text-sm text-fg-muted">{stat.unit}</span>{/if}
        </span>
        {#if stat.note}<span class="truncate text-xs text-fg-muted">{stat.note}</span>{/if}
      </a>
    {/snippet}
  </Tooltip>
{/snippet}

<div class="tile-strip grid-cols-2 lg:grid-cols-4">
  {@render tile(
    ArrowDownIcon,
    {
      icon: "text-download",
      tone: "text-download",
      label: "Downloaded",
      value: down[0],
      unit: down[1],
      note: plural(t.downloadedFiles, "file", "files")
    },
    "/downloads?state=completed"
  )}
  {@render tile(
    ArrowUpIcon,
    {
      icon: "text-upload",
      tone: "text-upload",
      label: "Uploaded",
      value: up[0],
      unit: up[1],
      note: plural(t.uploadedFiles, "file", "files")
    },
    "/uploads?state=completed"
  )}
  {@render tile(
    ChartPieIcon,
    {
      label: "Share ratio",
      value: t.ratio === null ? NONE : t.ratio.toFixed(2),
      tone: TONES[tone],
      note: "Uploaded / downloaded"
    },
    "/uploads"
  )}
  {@render tile(UserIcon, { label: "Users transferred with", ...peers }, "/users?has=transfers")}
</div>
