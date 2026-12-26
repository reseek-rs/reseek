<script lang="ts">
  import { page } from "$app/state";

  import JobsPage from "#lib/components/jobs/JobsPage.svelte";
  import { showAddress } from "#lib/lists/address.svelte.js";
  import { route } from "#lib/nav.js";

  // `?job=<id>` opens that job's parts, as links from the notifications do; the page takes it once
  const query = $derived(route(page.url).query);
</script>

<JobsPage {query} onquery={(next) => void showAddress("/jobs", next)} />
