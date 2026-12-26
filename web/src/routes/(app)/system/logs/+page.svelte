<script lang="ts">
  import { page } from "$app/state";

  import Logs from "#lib/components/system/Logs.svelte";
  import { showAddress } from "#lib/lists/address.svelte.js";
  import { route } from "#lib/nav.js";

  const query = $derived(route(page.url).query);
</script>

<Logs {query} onquery={(next) => void showAddress("/system/logs", next)} />
