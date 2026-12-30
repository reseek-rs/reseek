<script lang="ts">
  import ExternalLinkIcon from "@lucide/svelte/icons/external-link";

  import { api } from "#lib/api/client.js";
  import LoadError from "#lib/components/LoadError.svelte";
  import InfoList from "#lib/components/system/InfoList.svelte";
  import Badge from "#lib/components/ui/Badge.svelte";
  import Card from "#lib/components/ui/Card.svelte";
  import Disclosure from "#lib/components/ui/Disclosure.svelte";
  import * as Filter from "#lib/components/ui/filter/filter.js";
  import Skeleton from "#lib/components/ui/Skeleton.svelte";
  import { plural } from "#lib/format.js";
  import type { NoticePackage, Notices } from "#lib/licenses/notices.js";
  import thirdParty from "#lib/licenses/third-party.json";
  import { ListAddress, textField } from "#lib/lists/address.svelte.js";
  import { typedFilter } from "#lib/lists/filtered.js";
  import { matcher } from "#lib/lists/match.js";
  import { Loader } from "#lib/loader.svelte.js";
  import { call } from "#lib/request.js";
  import { useCrumbs } from "#lib/shell/crumbs.svelte.js";
  import { LICENSE, REPOSITORY } from "#lib/shell/project.js";
  import { Expansion } from "#lib/tree/expansion.svelte.js";

  // reseek's own license and source, the country data it downloads, then the code it ships from
  // others, by license
  type Props = {
    /** the address, which holds the filter */
    query: URLSearchParams;
    /** puts another address in its place */
    onquery: (query: URLSearchParams) => void;
  };

  let { query, onquery }: Props = $props();

  const countries = Loader.keyed("country-database", () =>
    call(() => api.GET("/api/v0/country-database"))
  );
  void countries.load();

  const notices: Notices = thirdParty;
  const PACKAGES = ["package", "packages"] as const;

  useCrumbs(() => [{ label: "Licenses" }]);

  const total = new Set(
    notices.licenses.flatMap((g) => g.packages.map((p) => `${p.registry}/${p.name}@${p.version}`))
  ).size;

  const address = new ListAddress(
    { text: textField("q") },
    () => query,
    (next) => onquery(next)
  );
  const typed = $derived(address.at.text);
  // a package is found by its name and its license, so a license's name shows its group whole
  const groups = $derived.by(() => {
    const match = matcher(typed);
    return notices.licenses
      .map((g) => ({ ...g, packages: g.packages.filter((p) => match(p.name, g.id)) }))
      .filter((g) => g.packages.length);
  });
  /** how many packages the filter leaves; one under two licenses counts once, as in the total */
  const shown = $derived(
    new Set(groups.flatMap((g) => g.packages.map((p) => `${p.registry}/${p.name}@${p.version}`)))
      .size
  );
  const filters = $derived(typedFilter(typed, () => address.filter({ text: "" })));
  let box = $state<HTMLInputElement | null>(null);

  const keyOf = (id: string, p: NoticePackage) => `${id}/${p.registry}/${p.name}@${p.version}`;

  // a text is put on the page only while its package is open
  const opened = new Expansion(false);

  const pageOf = (p: NoticePackage) =>
    p.registry === "npm"
      ? { href: `https://www.npmjs.com/package/${p.name}/v/${p.version}`, label: "On npm" }
      : { href: `https://crates.io/crates/${p.name}/${p.version}`, label: "On crates.io" };
</script>

<Card title="reseek">
  <InfoList>
    <dt>License</dt>
    <dd>
      <a href={LICENSE} target="_blank" rel="noreferrer" class="text-accent hover:underline">
        AGPL-3.0-only
      </a>
    </dd>
    <dt>Source</dt>
    <dd>
      <a href={REPOSITORY} target="_blank" rel="noreferrer" class="text-accent hover:underline">
        {REPOSITORY}
      </a>
    </dd>
    <!-- the default database's license asks for the link, so its line is there until another
         source is known, a failed load included -->
    {#if !countries.data || countries.data.source === "dbIpLite"}
      <dt>Country data</dt>
      <dd>
        {#if countries.loading}
          <Skeleton class="my-0.5 h-4 w-48" />
        {:else}
          <a
            href="https://db-ip.com"
            target="_blank"
            rel="noreferrer"
            class="text-accent hover:underline">
            IP Geolocation by DB-IP
          </a>,
          <a
            href="https://creativecommons.org/licenses/by/4.0/"
            target="_blank"
            rel="noreferrer"
            class="text-accent hover:underline">
            CC-BY-4.0
          </a>
        {/if}
      </dd>
    {/if}
  </InfoList>
  <LoadError loader={countries} />
</Card>

<section class="flex flex-col gap-section" aria-label="Third-party licenses">
  <div class="flex flex-wrap items-end justify-between gap-inline">
    <div class="flex flex-col gap-0.5">
      <h3 class="text-base leading-tight font-semibold tracking-tight">Third-party code</h3>
      <p class="text-sm text-fg-muted">
        {plural(total, "package", "packages")} reseek is built with
      </p>
    </div>
    <Filter.Text
      bind:value={() => typed, (value) => address.filter({ text: value })}
      bind:ref={box}
      noun={PACKAGES}
      class="w-full sm:w-64" />
  </div>
  <Filter.Summary {filters} {shown} {total} noun={PACKAGES} refocus={() => box?.focus()} />

  {#each groups as group (group.id)}
    <Card title={group.id} description={plural(group.packages.length, "package", "packages")}>
      <ul data-edge class="-mx-5 divide-y border-y">
        {#each group.packages as p (keyOf(group.id, p))}
          {const key = $derived(keyOf(group.id, p))}
          {const page = $derived(pageOf(p))}
          <li>
            <Disclosure
              bind:open={() => opened.isOpen(key), (open) => opened.set(key, open)}
              trigger="px-5 py-2 hover:bg-hover"
              panel="flex flex-col gap-3 px-5 py-3">
              {#snippet label()}
                <span class="min-w-0 font-medium wrap-anywhere">{p.name}</span>
                <span class="font-mono text-xs text-fg-muted">{p.version}</span>
                {#if p.registry === "npm"}<Badge>npm</Badge>{/if}
              {/snippet}
              <a
                href={page.href}
                target="_blank"
                rel="noreferrer"
                class="flex w-fit items-center gap-1 text-xs text-accent hover:underline">
                <ExternalLinkIcon class="size-3" />{page.label}
              </a>
              {#each p.texts as text (text)}
                <pre
                  class="max-h-[50svh] overflow-auto rounded-control bg-surface-muted p-3 font-mono text-xs wrap-anywhere whitespace-pre-wrap"
                  >{notices.texts[text]}</pre>
              {/each}
            </Disclosure>
          </li>
        {/each}
      </ul>
    </Card>
  {:else}
    <Card>
      <Filter.Empty {filters} {total} noun={PACKAGES} refocus={() => box?.focus()} />
    </Card>
  {/each}
</section>
