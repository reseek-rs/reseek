<script lang="ts">
  import LocateFixedIcon from "@lucide/svelte/icons/locate-fixed";
  import LocateOffIcon from "@lucide/svelte/icons/locate-off";
  import PauseIcon from "@lucide/svelte/icons/pause";
  import PlayIcon from "@lucide/svelte/icons/play";
  import ScanIcon from "@lucide/svelte/icons/scan";
  import Volume2Icon from "@lucide/svelte/icons/volume-2";
  import ZoomInIcon from "@lucide/svelte/icons/zoom-in";
  import ZoomOutIcon from "@lucide/svelte/icons/zoom-out";
  import { type Component, type Snippet, untrack } from "svelte";

  import { SCALES } from "#lib/analysis/analysis.js";
  import { playable, Playback, type Track } from "#lib/analysis/playback.svelte.js";
  import { guideColor, guideKey } from "#lib/analysis/spectrogram/draw.js";
  import { formatHz } from "#lib/analysis/spectrogram/frequency.js";
  import { ScaleMotion } from "#lib/analysis/spectrogram/scalemotion.svelte.js";
  import type { Scope } from "#lib/analysis/spectrogram/scope.svelte.js";
  import { formatTime, MIN_SPAN, showsAll } from "#lib/analysis/spectrogram/timeview.js";
  import { spectrogramView } from "#lib/analysis/spectrogram/view.svelte.js";
  import Button from "#lib/components/ui/Button.svelte";
  import Segmented from "#lib/components/ui/Segmented.svelte";
  import Tooltip from "#lib/components/ui/Tooltip.svelte";
  import { formatCount, formatDuration } from "#lib/format.js";

  import Minimap from "./Minimap.svelte";
  import Timeline from "./Timeline.svelte";
  import WindowSpectrum from "./WindowSpectrum.svelte";

  // the spectrogram, the waveform and the spectrum at the cursor as one unit on one time axis,
  // with the frequency scale, zoom and playback above it, the guide lines' legend, a strip of the
  // whole file and what the cursor is on. The plots stretch to the height given, with the spectrum
  // and what the caller adds in a column beside them that scrolls on its own, under them on a
  // phone. This is the one place reseek plays a file: it goes when the screen is left or shows
  // another file, and the sound with it
  type Props = {
    scope: Scope;
    /** the file to play, null when it can't be played */
    track: Track | null;
    /** what goes under the spectrum */
    aside?: Snippet;
  };

  let { scope, track, aside }: Props = $props();

  $effect(() => void scope.pictures.start());

  const layout = $derived(scope.layout);
  const scale = $derived(spectrogramView.scale ?? layout.scale);
  // the plots move to a new scale together; the choice itself is saved at the click
  const motion = new ScaleMotion(untrack(() => scale));
  $effect(() => motion.to(scale));
  $effect(() => () => motion.stop());
  const playback = new Playback();
  const codec = $derived(scope.report.claimed.codec);
  const canPlay = $derived(!!track && playable(track.filename, codec));
  const canToggle = $derived(canPlay && !playback.problem);
  const playing = $derived(playback.playing);
  $effect(() => playback.apply());

  // while it plays the cursor follows it a frame at a time
  $effect(() => {
    if (!playing) return;
    const shown = scope;
    let frame = requestAnimationFrame(function followed() {
      shown.played(playback.position());
      frame = requestAnimationFrame(followed);
    });
    return () => cancelAnimationFrame(frame);
  });

  /** Plays the file from the cursor, or pauses and resumes it once it has loaded */
  const toggle = () => {
    if (track && canToggle) void playback.toggle(track, codec, scope.cursor);
  };
  /** A reason the daemon gave, capitalized to stand on its own */
  const sentence = (reason: string) => `${reason.charAt(0).toUpperCase()}${reason.slice(1)}`;

  /** The user put the cursor somewhere: playback moves there too */
  const seek = (t: number) => {
    if (playback.src) playback.seek(t);
  };

  const windows = $derived(scope.report.windows ?? []);
  const window = $derived(windows[scope.window]);
  const readout = $derived.by(() => {
    const at = formatTime(scope.cursor, true);
    if (!window) return at;
    const level =
      window.cutoffHz === null || window.cutoffHz === undefined
        ? "near silent"
        : `cutoff at ${formatHz(window.cutoffHz)}`;
    return `${at}, in the window at ${formatTime(window.startSeconds)}: ${window.rmsDbfs.toFixed(1)} dBFS, ${level}`;
  });

  const all = $derived(showsAll(scope.view, scope.duration));
  const deepest = $derived(scope.view.span <= Math.min(MIN_SPAN, scope.duration) + 1e-9);
</script>

{#snippet tool(label: string, Icon: Component, run: () => void, disabled = false)}
  <Tooltip text={label}>
    {#snippet child({ props })}
      <Button {...props} variant="ghost" size="icon-sm" aria-label={label} {disabled} onclick={run}>
        <Icon />
      </Button>
    {/snippet}
  </Tooltip>
{/snippet}

{#if playback.src}
  <audio
    bind:this={playback.element}
    src={playback.src}
    bind:volume={spectrogramView.volume}
    onloadedmetadata={playback.loaded}
    onplay={() => (playback.playing = true)}
    onpause={() => (playback.playing = false)}
    onerror={() => void playback.failed()}></audio>
{/if}

<div
  class="grid gap-3 md:min-h-0 md:flex-1 md:grid-cols-[minmax(0,1fr)_clamp(16rem,30%,22rem)] md:grid-rows-[minmax(0,1fr)]">
  <div class="flex min-w-0 flex-col gap-2 md:min-h-0">
    <div class="flex flex-wrap items-center gap-1">
      {#if canToggle}
        <Button icon="start" variant="outline" size="sm" aria-pressed={playing} onclick={toggle}>
          {#if playing}<PauseIcon />Pause{:else}<PlayIcon />Play{/if}
        </Button>
        <span class="flex items-center gap-1 px-1">
          <Volume2Icon class="size-4 text-fg-muted" aria-hidden="true" />
          <input
            type="range"
            aria-label="Volume"
            min="0"
            max="1"
            step="0.05"
            bind:value={spectrogramView.volume}
            class="w-20 accent-(--color-accent)" />
        </span>
        <Tooltip text={scope.following ? "Following playhead" : "Not following playhead"}>
          {#snippet child({ props })}
            <Button
              {...props}
              variant="ghost"
              size="icon-sm"
              aria-label="Follow playhead"
              aria-pressed={scope.following}
              onclick={() => scope.setFollowing(!scope.following)}>
              {#if scope.following}<LocateFixedIcon />{:else}<LocateOffIcon />{/if}
            </Button>
          {/snippet}
        </Tooltip>
      {/if}
      <Segmented
        options={SCALES}
        bind:value={() => scale, (s) => (spectrogramView.scale = s)}
        label="Frequency scale" />
      <span class="ml-auto flex gap-0.5">
        {@render tool("Zoom out", ZoomOutIcon, () => scope.zoomAtCursor(0.5), all)}
        {@render tool("Zoom in", ZoomInIcon, () => scope.zoomAtCursor(2), deepest)}
        {@render tool("Show whole file", ScanIcon, () => scope.showAll(), all)}
      </span>
    </div>
    <div class="flex flex-wrap items-center gap-1" role="group" aria-label="Guide lines">
      {#each layout.guides as guide (guideKey(guide))}
        {const key = $derived(guideKey(guide))}
        {const color = $derived(guideColor(guide, layout.guides))}
        <button
          type="button"
          aria-pressed={!scope.hidden.has(key)}
          class={[
            "flex items-center gap-1.5 rounded-badge px-1.5 py-0.5 text-xs hover:bg-hover",
            scope.hidden.has(key) && "opacity-40"
          ]}
          onclick={() =>
            scope.hidden.has(key) ? scope.hidden.delete(key) : scope.hidden.add(key)
          }>
          <span
            class="h-0.5 w-3 ring-1 ring-border"
            style:background={
              guide.kind === "cutoff"
                ? `repeating-linear-gradient(90deg, ${color} 0 3px, transparent 3px 5px)`
                : color
            }></span>
          {guide.label}
        </button>
      {/each}
    </div>
    {#if scope.pictures.error}
      <!-- the daemon's reason says what to do, such as analyzing the file again -->
      <p class="rounded-control bg-plot p-4 text-sm text-plot-fg">
        {sentence(scope.pictures.error)}
      </p>
    {:else}
      <Timeline {scope} {motion} {readout} onseek={seek} ontoggle={toggle} />
      <Minimap {scope} {motion} />
      {#if scope.pictures.lost.waveform}
        <p class="text-xs text-fg-muted" role="status">
          Could not load the waveform: {scope.pictures.lost.waveform}
        </p>
      {/if}
      {#if scope.pictures.lost.tile}
        <p class="text-xs text-fg-muted" role="status">
          Part of the view is shown at lower detail: {scope.pictures.lost.tile}
        </p>
      {/if}
      <!-- read out as the user moves the cursor; quiet while playback moves it every frame -->
      <p class="text-xs font-medium tabular-nums" aria-live={playing ? "off" : "polite"}>
        {readout}
      </p>
      {#if track && !canPlay}
        <p class="text-xs text-fg-muted">This browser cannot play this file</p>
      {:else if playback.problem}
        <p class="text-xs text-fg-muted" role="status">{playback.problem}</p>
      {/if}
    {/if}
    {#if layout.sampled}
      <p class="text-xs text-fg-muted">
        Only {formatCount(scope.starts.length)} one-second samples of this
        {formatDuration(layout.durationSeconds)} file were analyzed; the hatched stretches were not
      </p>
    {/if}
  </div>
  <div class="flex min-w-0 flex-col gap-3 md:min-h-0 md:overflow-y-auto md:pr-1">
    <WindowSpectrum {scope} curve={motion.curve} />
    {@render aside?.()}
  </div>
</div>
