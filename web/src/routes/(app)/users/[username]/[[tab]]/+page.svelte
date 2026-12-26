<script lang="ts">
  import { goto } from "$app/navigation";
  import { page } from "$app/state";

  import { SERVER } from "#lib/chat/notices.js";
  import ProfilePage, { type ProfileTab } from "#lib/components/users/profile/ProfilePage.svelte";
  import { showAddress } from "#lib/lists/address.svelte.js";
  import { chatHref, route } from "#lib/nav.js";

  // /users/<name>[/shares|transfers|messages|activity], the Shares tab taking ?path=. Each tab
  // is a route of its own, so the Transfers and Activity lists each have the address to
  // themselves for their page
  const TABS: ProfileTab[] = ["overview", "shares", "transfers", "messages", "activity"];
  const username = $derived(page.params.username ?? "");
  const tab = $derived(TABS.find((t) => t === page.params.tab) ?? "overview");
  const at = $derived(route(page.url));
  const path = $derived(at.query.get("path"));

  // the name the server's notices come from has no profile, only its pane
  $effect(() => {
    if (username === SERVER) void goto(chatHref(SERVER), { replace: true });
  });
</script>

{#if username !== SERVER}
  {#key username}
    <ProfilePage
      {username}
      {tab}
      {path}
      query={at.query}
      onquery={(next) => void showAddress(at.path, next)} />
  {/key}
{/if}
