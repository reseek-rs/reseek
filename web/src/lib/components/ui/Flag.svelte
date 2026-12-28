<script lang="ts" module>
  // the package's 4:3 flags, one image file per two-letter code, which the browser fetches only for
  // the countries it shows rather than every page loading them inlined in its script. `xx` is left
  // out, since it is the package's placeholder box. the files with longer names are subdivisions
  // and unions, which no country code from the server or the country database names.
  const FILES = import.meta.glob<string>(
    ["/node_modules/flag-icons/flags/4x3/??.svg", "!/node_modules/flag-icons/flags/4x3/xx.svg"],
    { eager: true, query: "?url&no-inline", import: "default" }
  );
  const FLAGS = new Map(
    Object.entries(FILES).map(([path, url]) => [path.slice(-6, -4).toUpperCase(), url])
  );
</script>

<script lang="ts">
  import Tooltip from "#lib/components/ui/Tooltip.svelte";
  import { wakeOnPointer } from "#lib/lists/wake.js";
  import { countryName } from "#lib/users/countries.js";

  // a country as an image of its flag, since Windows has no flag emoji, with its name as the label
  // and tooltip; nothing for a code with no flag
  type Props = {
    /** as the daemon gives it: the server's word, else the country database's */
    code: string | null | undefined;
    /**
     * its tooltip waits for its row to wake, as `Tooltip`'s `dormant`. Left out, it waits for a
     * mouse or a pen to come to the flag itself, so a list of flags mounts no tooltip of its own
     */
    dormant?: boolean;
  };

  let { code, dormant }: Props = $props();

  let asleep = $state(true);
  const wake = wakeOnPointer(() => (asleep = false));

  const country = $derived(code?.toUpperCase() ?? "");
  const url = $derived(FLAGS.get(country));
</script>

{#if url}
  {const name = $derived(countryName(country))}
  <Tooltip text={name} dense dormant={dormant ?? asleep}>
    {#snippet child({ props })}
      <img
        onpointerenter={dormant === undefined ? wake : undefined}
        {...props}
        src={url}
        alt={name}
        draggable="false"
        class="h-3 w-4 shrink-0 rounded-[1px] object-cover outline -outline-offset-1 outline-fg/15" />
    {/snippet}
  </Tooltip>
{/if}
