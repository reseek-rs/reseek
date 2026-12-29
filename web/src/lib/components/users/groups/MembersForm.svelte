<script lang="ts">
  import XIcon from "@lucide/svelte/icons/x";
  import { untrack } from "svelte";

  import Field from "#lib/components/Field.svelte";
  import LoadError from "#lib/components/LoadError.svelte";
  import Badge from "#lib/components/ui/Badge.svelte";
  import Input from "#lib/components/ui/Input.svelte";
  import * as Suggest from "#lib/components/ui/suggest/suggest.js";
  import Switch from "#lib/components/ui/Switch.svelte";
  import Tooltip from "#lib/components/ui/Tooltip.svelte";
  import UserEntry from "#lib/components/users/UserEntry.svelte";
  import Username from "#lib/components/users/Username.svelte";
  import { columnOf, NOT_SET } from "#lib/config/sections.js";
  import { capital, listText } from "#lib/format.js";
  import { Loader } from "#lib/loader.svelte.js";
  import { canManage } from "#lib/users/actions.js";
  import { countriesIn, countryName } from "#lib/users/countries.js";
  import { UserFinder, userOf, userValue } from "#lib/users/finder.svelte.js";
  import {
    BOUND_KEYS,
    boundField,
    chosenGroups,
    GROUPS,
    type RulesDraft
  } from "#lib/users/groups.js";
  import { users } from "#lib/users/users.svelte.js";

  // who is in a group: its rules, and the users put in it by hand, whose changes wait for the
  // group's save like the rest of the form
  type Props = {
    /** the group's name, empty for a new one, which nobody is in yet */
    group: string;
    /** the daemon's help for a setting of a group, by its dotted key */
    help: (key: string) => string;
    /** the country database is off, so the countries hold for no one */
    databaseOff: boolean;
    rules: RulesDraft;
    /** the users to put in the group and take out of it by hand */
    byHand: { added: string[]; removed: string[] };
  };

  let { group, help, databaseOff, rules = $bindable(), byHand = $bindable() }: Props = $props();

  const SWITCHES = ["buddies", "privileged"] as const;
  const BY_HAND = "Added by hand";

  const codes = $derived(countriesIn(rules.countries));
  const countriesInvalid = $derived("error" in codes);
  const countriesHint = $derived.by(() => {
    if ("error" in codes) return codes.error;
    if (!codes.length) return undefined;
    const names = listText(codes.map(countryName));
    return databaseOff ? `${names}. The country database is off.` : names;
  });

  /** the users in the group by hand as it is saved */
  const held = new Loader(async () => {
    // the text matches the groups we chose for a user, which leaves out those only a rule puts here
    const outcome = await users.every({ q: group, group, sort: "username", order: "asc" });
    if (!outcome.ok) return outcome;
    const members = outcome.data.filter((u) => chosenGroups(u.groups).includes(group));
    return { ok: true as const, data: members.map((u) => u.username) };
  });
  untrack(() => {
    if (group) void held.load();
  });
  const isHeld = (name: string) => !!held.data?.includes(name);
  const listed = $derived([
    ...(held.data ?? []).filter((name) => !byHand.removed.includes(name)),
    ...byHand.added.filter((name) => !isHeld(name))
  ]);

  let typed = $state("");
  let open = $state(false);
  // a name is taken as typed, spaces at its ends too
  const text = $derived(typed.trim() ? typed : "");
  const refused = $derived(!!text && !canManage(text));
  const finder = new UserFinder(() => text);
  // a user the directory holds goes before the name as typed, which may be the start of theirs
  const first = $derived(
    finder.matches.length ? finder.first : finder.unknown ? userValue(text) : null
  );

  const add = (name: string) => {
    typed = "";
    byHand = {
      added: listed.includes(name) || isHeld(name) ? byHand.added : [...byHand.added, name],
      removed: byHand.removed.filter((n) => n !== name)
    };
  };
  const remove = (name: string) => {
    byHand = {
      added: byHand.added.filter((n) => n !== name),
      removed: isHeld(name) ? [...byHand.removed, name] : byHand.removed
    };
  };
</script>

<section class="flex flex-col gap-3" aria-labelledby="group-members">
  <h4 id="group-members" class="text-sm font-medium">Members</h4>
  <div class="grid grid-cols-[minmax(0,1fr)] gap-3 sm:grid-cols-2">
    {#each SWITCHES as key (key)}
      <div class="flex items-center gap-2">
        <Switch id={`group-${key}`} bind:checked={rules[key]} />
        <Tooltip text={help(key)} dense>
          {#snippet child({ props })}
            <label {...props} for={`group-${key}`} class="text-sm">
              {columnOf(GROUPS, key).label}
            </label>
          {/snippet}
        </Tooltip>
      </div>
    {/each}
    {#each BOUND_KEYS as key (key)}
      <Field label={boundField(key).label} for={`group-${key}`}>
        <Input
          id={`group-${key}`}
          class="tabular-nums"
          inputmode="numeric"
          placeholder={capital(boundField(key).placeholder ?? NOT_SET)}
          bind:value={rules.bounds[key]} />
      </Field>
    {/each}
    <Field label={columnOf(GROUPS, "countries").label} for="group-countries" hint={countriesHint}>
      <Input
        id="group-countries"
        class="font-mono"
        autocomplete="off"
        spellcheck="false"
        placeholder="SE, NO"
        aria-invalid={countriesInvalid || undefined}
        aria-describedby={countriesHint ? "group-countries-hint" : undefined}
        bind:value={rules.countries} />
    </Field>
    <Field label={BY_HAND} for="group-user">
      <Suggest.Box
        id="group-user"
        bind:value={typed}
        bind:open
        first={refused ? null : first}
        settle={finder.settled}
        listed={!refused && (finder.unknown || !!finder.matches.length)}
        onchoose={(value) => add(userOf(value))}
        autocomplete="off"
        placeholder="Username">
        <!-- entries made anew move the highlight back to the first when the users arrive -->
        {#key finder.found}
          {#each finder.matches as u (u.username)}
            <Suggest.Item value={userValue(u.username)}>
              <UserEntry user={{ name: u.username, summary: u }} {text} />
            </Suggest.Item>
          {/each}
          {#if finder.unknown}
            <Suggest.Item value={userValue(text)}>
              <span class="min-w-0 truncate">Add {text}</span>
            </Suggest.Item>
          {/if}
        {/key}
      </Suggest.Box>
    </Field>
  </div>
  <LoadError loader={held} />
  {#if listed.length}
    <ul aria-label={BY_HAND} class="flex max-h-40 flex-wrap gap-1 overflow-y-auto">
      {#each listed as name (name)}
        <li class="flex max-w-full">
          <Badge tone="outline" class="inline-flex items-center gap-1">
            <Username plain {name} />
            <button
              type="button"
              class="-mr-0.5 shrink-0 rounded-badge hover:bg-hover"
              aria-label={`Remove ${name}`}
              onclick={() => remove(name)}>
              <XIcon class="size-3" />
            </button>
          </Badge>
        </li>
      {/each}
    </ul>
  {/if}
</section>
