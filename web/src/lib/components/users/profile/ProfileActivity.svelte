<script lang="ts" module>
  /** the activity has no filters, only its page in the address */
  const FIELDS = {};
</script>

<script lang="ts">
  import HistoryIcon from "@lucide/svelte/icons/history";

  import LoadError from "#lib/components/LoadError.svelte";
  import EmptyState from "#lib/components/ui/EmptyState.svelte";
  import PageFooter from "#lib/components/ui/PageFooter.svelte";
  import Skeleton from "#lib/components/ui/Skeleton.svelte";
  import Time from "#lib/components/ui/Time.svelte";
  import { ListAddress } from "#lib/lists/address.svelte.js";
  import { Paged } from "#lib/lists/paged.svelte.js";
  import type { Place } from "#lib/lists/pages.js";
  import { content } from "#lib/shell/content.svelte.js";
  import { activityReader, type Entry } from "#lib/users/activity.js";

  // a newest-first timeline of what happened with one user, a page at a time, the page in the
  // address
  type Props = {
    username: string;
    /** the address, which holds the page shown */
    query: URLSearchParams;
    /** puts another address in its place */
    onquery: (query: URLSearchParams) => void;
  };

  let { username, query, onquery }: Props = $props();

  const address = new ListAddress(
    FIELDS,
    () => query,
    (next) => onquery(next)
  );
  const paged = new Paged({
    key: (e: Entry) => e.key,
    query: () => username,
    place: () => address.at,
    onplace: (place) => address.set(place),
    read: activityReader()
  });
  const LINES = ["line", "lines"] as const;
  /** Shows another page from its top */
  const goPlace = (next: Place) => {
    paged.go(next);
    content.scroller?.scrollTo({ top: 0 });
  };
</script>

<LoadError loader={paged} />

{#if !paged.loaded}
  <Skeleton class="h-40" />
{:else if !paged.items.length}
  {#if !paged.error}
    <EmptyState icon={HistoryIcon} title="No activity with this user yet" />
  {/if}
{:else}
  <ol class="flex flex-col rounded-card border bg-surface">
    {#each paged.items as entry (entry.key)}
      <li class="flex gap-4 border-b px-4 py-2 text-sm last:border-b-0">
        <time class="w-40 shrink-0 text-xs text-fg-muted" datetime={entry.at}>
          <Time at={entry.at} as="full" />
        </time>
        <span class="min-w-0 wrap-anywhere">{entry.text}</span>
      </li>
    {/each}
  </ol>
  <PageFooter
    place={{ page: paged.page, size: paged.size }}
    total={paged.total}
    noun={LINES}
    onplace={goPlace} />
{/if}
