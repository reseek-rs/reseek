<script lang="ts">
  import DownloadIcon from "@lucide/svelte/icons/download";
  import ExternalLinkIcon from "@lucide/svelte/icons/external-link";
  import MegaphoneIcon from "@lucide/svelte/icons/megaphone";
  import { untrack } from "svelte";

  import { api, type Schemas } from "#lib/api/client.js";
  import { app } from "#lib/app.svelte.js";
  import Button from "#lib/components/ui/Button.svelte";
  import Dialog from "#lib/components/ui/Dialog.svelte";
  import Skeleton from "#lib/components/ui/Skeleton.svelte";
  import Time from "#lib/components/ui/Time.svelte";
  import Tooltip from "#lib/components/ui/Tooltip.svelte";
  import { Loader } from "#lib/loader.svelte.js";
  import { call } from "#lib/request.js";
  import { RELEASES } from "#lib/shell/project.js";
  import { viewport } from "#lib/ui/viewport.svelte.js";

  /** why the Update button does nothing, by how this copy was installed */
  const UPDATED_BY: Record<Schemas["InstallKind"], string> = {
    docker: "Update reseek with Docker",
    nix: "Update reseek with Nix",
    standalone: "Not available yet"
  };

  const version = $derived(app.state?.version);
  let open = $state(false);
  let whole = $state(false);
  /** whether the notes are taller than the room they are first given */
  let cut = $state(false);

  const release = new Loader(() => call(() => api.GET("/api/v0/application/release")));
  // read as the dialog opens, and again when a later check found a newer release
  $effect(() => {
    if (open && version?.latest) untrack(() => void release.load());
  });

  // answers once the notes are laid out, and again when their box changes
  const measured = (el: HTMLElement) => {
    const seen = new ResizeObserver(() => (cut = el.scrollHeight > el.clientHeight));
    seen.observe(el);
    return () => seen.disconnect();
  };
</script>

{#if version?.isUpdateAvailable}
  <Button
    icon={viewport.sm ? "start" : undefined}
    variant="ghost"
    size="sm"
    class="text-warning-soft-fg"
    onclick={() => (open = true)}>
    <MegaphoneIcon class="text-warning-icon" />
    <span class="max-sm:sr-only">Update available</span>
  </Button>
  <Dialog bind:open title="Update available" class="w-[min(36rem,calc(100vw-2rem))]">
    <p class="text-sm">
      reseek <strong class="whitespace-nowrap">{version.latest}</strong> is available. You are
      running version <strong class="whitespace-nowrap">{version.current}</strong>.
    </p>
    {#if release.loading}
      <Skeleton class="h-32" />
    {:else if release.data?.notes}
      <section class="flex flex-col gap-2 rounded-control border bg-surface-muted/50 p-3">
        <h3 class="flex items-baseline justify-between gap-2 text-sm font-medium">
          Release notes
          {#if release.data.publishedAt}
            <Time at={release.data.publishedAt} class="text-xs font-normal text-fg-muted" />
          {/if}
        </h3>
        <div class={[!whole && "max-h-56 overflow-hidden"]} {@attach measured}>
          <!-- the Markdown reader is loaded for the notes, so a cold load never carries it -->
          {#await import("#lib/components/ui/Markdown.svelte") then { default: Markdown }}
            <Markdown text={release.data.notes} />
          {/await}
        </div>
        {#if cut && !whole}
          <button
            type="button"
            class="self-start text-xs text-accent hover:underline"
            onclick={() => (whole = true)}>
            Show more
          </button>
        {/if}
      </section>
    {/if}
    {#snippet footer()}
      <Button
        icon="start"
        variant="outline"
        href={version.latestUrl ?? RELEASES}
        target="_blank"
        rel="noreferrer">
        <ExternalLinkIcon />View on GitHub
      </Button>
      <Tooltip text={UPDATED_BY[version.install]}>
        {#snippet child({ props })}
          <Button {...props} icon="start" aria-disabled="true"><DownloadIcon />Update</Button>
        {/snippet}
      </Tooltip>
    {/snippet}
  </Dialog>
{/if}
