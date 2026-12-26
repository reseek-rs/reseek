<script lang="ts">
  import { page } from "$app/state";

  import Licenses from "#lib/components/licenses/Licenses.svelte";
  import { showAddress } from "#lib/lists/address.svelte.js";
  import { route } from "#lib/nav.js";

  const query = $derived(route(page.url).query);
</script>

<Licenses {query} onquery={(next) => void showAddress("/system/info/licenses", next)} />
