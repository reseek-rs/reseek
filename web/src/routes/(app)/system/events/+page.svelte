<script lang="ts">
  import { page } from "$app/state";

  import Events from "#lib/components/system/Events.svelte";
  import { showAddress } from "#lib/lists/address.svelte.js";
  import { route } from "#lib/nav.js";

  const query = $derived(route(page.url).query);
</script>

<Events {query} onquery={(next) => void showAddress("/system/events", next)} />
