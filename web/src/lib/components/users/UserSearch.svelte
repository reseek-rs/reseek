<script lang="ts">
  import SearchIcon from "@lucide/svelte/icons/search";

  import {
    FILTER_SETTLE_MS,
    FILTERING,
    takeFilterShortcut
  } from "#lib/components/ui/filter/filter.js";
  import * as Suggest from "#lib/components/ui/suggest/suggest.js";
  import { FILTER } from "#lib/ui/bindings.js";
  import { keysAria } from "#lib/ui/keys.js";
  import { UserFinder } from "#lib/users/finder.svelte.js";

  import UserEntries from "./UserEntries.svelte";

  type Props = {
    /** the text a moment after typing stops, which the list under the box filters by */
    onsearch: (text: string) => void;
    /** what is typed in the box */
    typed?: string;
  };

  let { onsearch, typed = $bindable("") }: Props = $props();

  let open = $state(false);
  let box = $state<HTMLInputElement | null>(null);

  // a name is looked up as written, spaces at its ends too, which make it another user's
  const text = $derived(typed.trim() ? typed : "");
  // it narrows the list under it, so it settles and takes `/` like every list's filter box
  const finder = new UserFinder(() => text, {
    pause: FILTER_SETTLE_MS,
    onread: (value) => onsearch(value),
    onmissed: () => (open = true)
  });
  $effect(() => {
    if (box) return takeFilterShortcut(box);
  });
</script>

<Suggest.Box
  bind:value={typed}
  bind:open
  bind:ref={box}
  first={finder.first}
  listed={finder.unknown || !!finder.matches.length}
  hold={finder.asking}
  settle={finder.settled}
  onchoose={finder.choose}
  ondismiss={finder.abandon}
  icon={SearchIcon}
  wrapperClass="w-full md:w-64"
  type="search"
  autocomplete="off"
  placeholder="Username, group or note"
  aria-label="Search users"
  aria-keyshortcuts={keysAria(FILTER.focus)}
  class={[text && FILTERING]}>
  <UserEntries {finder} {text} />
</Suggest.Box>
