<script lang="ts">
  import EllipsisIcon from "@lucide/svelte/icons/ellipsis";
  import XIcon from "@lucide/svelte/icons/x";
  import type { Snippet } from "svelte";

  import type { Target } from "#lib/analysis/analysis.js";
  import { FileReport } from "#lib/analysis/report.svelte.js";
  import { slots } from "#lib/analysis/slots.svelte.js";
  import AnalysisSection from "#lib/components/analysis/AnalysisSection.svelte";
  import Button from "#lib/components/ui/Button.svelte";
  import * as Menu from "#lib/components/ui/menu/menu.js";
  import Progress from "#lib/components/ui/Progress.svelte";
  import Tooltip from "#lib/components/ui/Tooltip.svelte";
  import Username from "#lib/components/users/Username.svelte";
  import { FILE_ACTIONS as A } from "#lib/files/actions.js";
  import { type Field, inspector } from "#lib/inspector/inspector.svelte.js";

  import Fields from "./Fields.svelte";
  import Section from "./Section.svelte";

  // one file in the inspector, whichever list it came from: what it is and what to do with it,
  // always in view, then the folded sections, those with nothing to show left out
  type Props = {
    name: string;
    /** the full path, shown when the name is pointed at */
    path: string;
    /** the file's state chips */
    chips?: Snippet;
    /** its size, or how much of it has moved */
    size?: string | null;
    /** how far it has moved, while it moves */
    percent?: number | null;
    username?: string;
    /** the main actions, before Open in Analysis */
    actions?: Snippet;
    /** the rest of the file's actions, a menu's content */
    menu?: Snippet;
    details?: Field[];
    /** the file as the analyzer names it, for a file the analyzer takes */
    analysis?: Target | null;
    history?: Snippet;
    /** raw values, each with a copy button */
    technical?: Field[];
  };

  let {
    name,
    path,
    chips,
    size,
    percent = null,
    username,
    actions,
    menu,
    details = [],
    analysis = null,
    history,
    technical = []
  }: Props = $props();

  const analyzed = new FileReport(() => analysis);

  // the file can leave while focus is on its header or in its menu, as when the menu removes it.
  // bits-ui gives focus back to the menu's trigger only while the trigger is in the document, and
  // the header leaves before the menu's portal does, so focus is looked at once both have gone
  $effect(() => () => queueMicrotask(() => inspector.recover()));

  /** Keeps focus where it is at a press, so the keys go on moving through the list after one */
  const keepsFocus = (node: HTMLElement) => {
    const hold = (e: MouseEvent) => e.preventDefault();
    node.addEventListener("mousedown", hold);
    return () => node.removeEventListener("mousedown", hold);
  };
</script>

<header class="flex items-center gap-2 px-4 pt-3">
  <Tooltip text={path}>
    {#snippet child({ props })}
      <h2 {...props} class="min-w-0 flex-1 truncate font-medium" dir="auto">{name}</h2>
    {/snippet}
  </Tooltip>
  {#if menu}
    <Menu.Root>
      <Menu.Trigger>
        {#snippet child({ props })}
          <Button {...props} variant="ghost" size="icon-sm" aria-label="More actions">
            <EllipsisIcon />
          </Button>
        {/snippet}
      </Menu.Trigger>
      {@render menu()}
    </Menu.Root>
  {/if}
  <Button
    variant="ghost"
    size="icon-sm"
    aria-label="Close details"
    onclick={() => inspector.close()}>
    <XIcon />
  </Button>
</header>
<div class="flex flex-col gap-2 px-4 pt-1 pb-3 text-sm">
  {#if chips}
    <div class="flex min-w-0 flex-wrap items-center gap-1.5">{@render chips()}</div>
  {/if}
  {#if size}<p class="text-fg-muted tabular-nums">{size}</p>{/if}
  {#if percent !== null}
    <Progress value={percent} label="Progress" class="h-2" />
  {/if}
  {#if username}
    <p class="min-w-0 truncate"><Username name={username} /></p>
  {/if}
  <div class="flex flex-wrap gap-inline empty:hidden" {@attach keepsFocus}>
    {@render actions?.()}
    {#if analysis}
      <Button icon="start" variant="outline" size="sm" onclick={() => slots.open(analysis, name)}>
        <A.openAnalysis.icon />{A.openAnalysis.label}
      </Button>
      {#if slots.occupied}
        <Button
          icon="start"
          variant="outline"
          size="sm"
          onclick={() => slots.compare(analysis, name)}>
          <A.compare.icon />{A.compare.label}
        </Button>
      {/if}
    {/if}
  </div>
</div>
<div class="min-h-0 flex-1 overflow-y-auto">
  {#if details.some((f) => f.value)}
    <Section id="details" title="Details"><Fields fields={details} /></Section>
  {/if}
  {#if analysis}
    <Section id="analysis" title="Analysis">
      <AnalysisSection {analyzed} target={analysis} {name} />
    </Section>
  {/if}
  {#if history}
    <Section id="history" title="History">{@render history()}</Section>
  {/if}
  {#if technical.some((f) => f.value)}
    <Section id="technical" title="Technical"><Fields fields={technical} copy /></Section>
  {/if}
</div>
