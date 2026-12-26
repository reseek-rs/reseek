<script lang="ts">
  import { page } from "$app/state";

  import TransfersPage from "#lib/components/transfers/TransfersPage.svelte";
  import { showAddress } from "#lib/lists/address.svelte.js";
  import { route } from "#lib/nav.js";

  // ?state=<chips> opens the list filtered, as the dashboard's figures link to it
  const query = $derived(route(page.url).query);
</script>

<TransfersPage direction="upload" {query} onquery={(next) => void showAddress("/uploads", next)} />
