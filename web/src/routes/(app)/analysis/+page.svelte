<script lang="ts">
  import { page } from "$app/state";

  import { shown } from "#lib/analysis/shown.svelte.js";
  import AnalysisPage from "#lib/components/analysis/AnalysisPage.svelte";
  import { route } from "#lib/nav.js";

  // the address names the file, so a link, a reload and Back all show the same. The URL changes
  // before this page goes, and an address of another screen says nothing about the file
  $effect(() => {
    const { path, query } = route(page.url);
    if (path === "/analysis") shown.follow(query);
  });
</script>

<AnalysisPage />
