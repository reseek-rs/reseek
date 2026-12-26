<script lang="ts">
  import Crumbs from "#lib/components/shell/Crumbs.svelte";
  import Notice from "#lib/components/ui/Notice.svelte";
  import { href } from "#lib/nav.js";
  import { session } from "#lib/session.svelte.js";

  import LiveLogs from "./LiveLogs.svelte";
  import LogFiles from "./LogFiles.svelte";

  // the live log and the log files, for administrators. The address names the tab, and the live
  // log keeps its filters beside it
  type Props = {
    query: URLSearchParams;
    /** puts another address in its place */
    onquery: (query: URLSearchParams) => void;
  };
  let { query, onquery }: Props = $props();

  const tab = $derived(query.get("tab") === "history" ? "history" : "live");
</script>

{#if !session.can("Administrator")}
  <Notice kind="info">Only administrators can view logs</Notice>
{:else}
  <Crumbs steps={[{ label: tab === "history" ? "History" : "Live" }]} />
  <nav aria-label="Logs" class="flex gap-1">
    {#each
      [
        { id: "live", title: "Live" },
        { id: "history", title: "History" }
      ] as t (t.id)
    }
      <a
        href={href(`/system/logs?tab=${t.id}`)}
        aria-current={tab === t.id ? "page" : undefined}
        class="nav-tab">
        {t.title}
      </a>
    {/each}
  </nav>
  {#if tab === "history"}<LogFiles />{:else}<LiveLogs {query} {onquery} />{/if}
{/if}
