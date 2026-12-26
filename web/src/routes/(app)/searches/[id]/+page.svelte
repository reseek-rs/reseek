<script lang="ts">
  import { page } from "$app/state";

  import SearchDetail from "#lib/components/search/SearchDetail.svelte";
  import { showAddress } from "#lib/lists/address.svelte.js";
  import { route } from "#lib/nav.js";

  const id = $derived(page.params.id ?? "");
  // ?q=<filter> filters the results
  const here = $derived(route(page.url));
</script>

<!-- a new id, as after Search Again, starts the page over -->
{#key id}
  <SearchDetail {id} query={here.query} onquery={(next) => void showAddress(here.path, next)} />
{/key}
