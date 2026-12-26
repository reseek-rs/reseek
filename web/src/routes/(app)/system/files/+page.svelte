<script lang="ts">
  import { page } from "$app/state";

  import Files from "#lib/components/system/Files.svelte";
  import { showAddress } from "#lib/lists/address.svelte.js";
  import { route } from "#lib/nav.js";

  // /system/files?root=downloads|incomplete&path=<folder under it>&show=<analysis filter>
  const query = $derived(route(page.url).query);
  const root = $derived(query.get("root") === "incomplete" ? "incomplete" : "downloads");
</script>

<Files
  {root}
  path={query.get("path") ?? ""}
  {query}
  onquery={(next) => void showAddress("/system/files", next)} />
