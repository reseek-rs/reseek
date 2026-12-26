<script lang="ts">
  import type { ComponentProps } from "svelte";

  import Notice from "#lib/components/ui/Notice.svelte";
  import Skeleton from "#lib/components/ui/Skeleton.svelte";

  import type CodeEditor from "./CodeEditor.svelte";

  // text as code, to read or to edit. the editor is the heaviest code of the app and few visits
  // show it, so it is loaded as it is first shown, and from here only: a second place that
  // imports it would make it code screens share, which every load then carries
  let props: ComponentProps<typeof CodeEditor> = $props();
</script>

{#await import("./CodeEditor.svelte")}
  <Skeleton class={props.class} />
{:then { default: Editor }}
  <Editor {...props} />
{:catch}
  <Notice kind="error">Could not load the editor. Reload the page</Notice>
{/await}
