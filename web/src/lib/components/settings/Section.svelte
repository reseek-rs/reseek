<script lang="ts">
  import ChevronDownIcon from "@lucide/svelte/icons/chevron-down";
  import { untrack } from "svelte";
  import { SvelteSet } from "svelte/reactivity";

  import { type NotifyMode, showsDesktop } from "#lib/chat/modes.js";
  import AddShare from "#lib/components/system/AddShare.svelte";
  import Button from "#lib/components/ui/Button.svelte";
  import Card from "#lib/components/ui/Card.svelte";
  import CopyIcon from "#lib/components/ui/CopyIcon.svelte";
  import * as Menu from "#lib/components/ui/menu/menu.js";
  import Textarea from "#lib/components/ui/Textarea.svelte";
  import { clearing, editability, fileOf } from "#lib/config/editability.js";
  import {
    type ConfigView,
    controlOf,
    type Draft,
    errorsByKey,
    fromDraft,
    toDraft
  } from "#lib/config/fields.js";
  import { fieldMatches } from "#lib/config/find.js";
  import { asNixSettings } from "#lib/config/nix.js";
  import { type Field, type Section } from "#lib/config/sections.js";
  import { valueAt, withValueAt } from "#lib/config/values.js";
  import {
    changedBetween,
    changedText,
    changedUnder,
    patchFile,
    patchOverrides
  } from "#lib/config/write.js";
  import { CopyButton } from "#lib/feedback/clipboard.svelte.js";
  import { toast } from "#lib/feedback/toast.svelte.js";
  import { listText, plural } from "#lib/format.js";
  import { same } from "#lib/lists/keyed.svelte.js";
  import { href } from "#lib/nav.js";
  import type { Outcome } from "#lib/request.js";
  import { UNTIL_RESTART } from "#lib/wording.js";

  import DesktopPermission from "./DesktopPermission.svelte";
  import FieldRow from "./FieldRow.svelte";
  import OidcTest from "./OidcTest.svelte";

  type Props = {
    section: Section;
    view: ConfigView;
    /**
     * reloads the view after a write, or after a write was refused because the options or the file
     * changed since it was read
     */
    onchanged: () => Promise<void>;
    /** what the settings search holds: only the options it finds show */
    query?: string;
    /** how many of the section's options differ from what runs, for the page's bar */
    changes?: number;
  };

  let { section, view, onchanged, query = "", changes = $bindable(0) }: Props = $props();

  const fields = $derived(section.fields.filter((f) => f.key in view.fields));
  /** the options the search finds; every one without a search */
  const found = $derived(fields.filter((f) => fieldMatches(f, view.fields[f.key], query)));
  /** Whether `field` is the first of a subheading, and the search finds something under it */
  const opensHeading = (field: Field, i: number) =>
    !!field.heading &&
    field.heading !== fields[i - 1]?.heading &&
    found.some((f) => f.heading === field.heading);
  const controls = $derived(
    Object.fromEntries(fields.map((f) => [f.key, controlOf(f, view.fields[f.key])]))
  );
  const edits = $derived(Object.fromEntries(fields.map((f) => [f.key, editability(view, f.key)])));
  /** why each value can't be cleared from here, for those a file holds */
  const held = $derived(Object.fromEntries(fields.map((f) => [f.key, clearing(view, f.key)])));

  // the running values as the controls hold them
  const running = $derived(
    Object.fromEntries(
      fields.map((f) => [f.key, toDraft(controls[f.key], valueAt(view.values, f.key))])
    ) as Record<string, Draft>
  );
  let loaded: Record<string, Draft> = untrack(() => running);
  let draft = $state<Record<string, Draft>>(untrack(() => ({ ...running })));
  /** keys whose running value changed under an edit still in progress */
  let moved = $state<string[]>([]);
  let errors = $state<Record<string, string>>({});
  /** how many writes each key has had, so its control starts afresh after one */
  let written = $state<Record<string, number>>({});

  // a reload (a save here, or a change from elsewhere) takes the new values into fields that
  // weren't edited, so an edit in progress is kept and marked instead of lost
  $effect(() => {
    const next = running;
    untrack(() => {
      if (next === loaded) return;
      const shifted: string[] = [];
      draft = Object.fromEntries(
        Object.entries(next).map(([key, value]) => {
          const edited = !same(draft[key], loaded[key]);
          if (edited && !same(value, loaded[key])) shifted.push(key);
          return [key, edited ? draft[key] : value];
        })
      );
      // a key stays marked while its draft is still an edit of what runs
      const still = moved.filter((key) => !shifted.includes(key) && !same(draft[key], next[key]));
      moved = [...still, ...shifted];
      loaded = next;
    });
  });

  const changed = $derived(fields.filter((f) => !same(draft[f.key], running[f.key])));
  /** the changed options a save writes to their files, and those an apply sets at runtime */
  const toSave = $derived(changed.filter((f) => edits[f.key].mode === "save"));
  const toApply = $derived(changed.filter((f) => edits[f.key].mode === "runtime"));
  /** a notification mode in view, saved or not, needs the browser's permission */
  const wantsDesktop = $derived(
    found.some((f) => controls[f.key] === "notify-mode" && showsDesktop(draft[f.key] as NotifyMode))
  );
  // the page's bar counts every section's changes
  $effect(() => {
    changes = changed.length;
  });

  /** the drafts put back to the default, which a save writes by taking the key out */
  const defaulted = new SvelteSet<string>();
  /** The default of `key` as its control holds it, undefined for a secret, which shows no value */
  const defaultDraft = (key: string): Draft | undefined => {
    const info = view.fields[key];
    return info.secret ? undefined : toDraft(controls[key], info.default ?? null);
  };
  /** whether what runs for `key` is not its default, null where that can't be told */
  const custom = (key: string): boolean | null => {
    const fallback = defaultDraft(key);
    return fallback === undefined ? null : !same(running[key], fallback);
  };
  const toDefault = (key: string) => {
    const fallback = defaultDraft(key);
    if (fallback === undefined) return;
    draft[key] = fallback;
    defaulted.add(key);
    written[key] = (written[key] ?? 0) + 1;
  };
  const enabled = (field: Field) =>
    !field.enabledWhen ||
    field.enabledWhen.values.some((v) => {
      const at = draft[field.enabledWhen!.key] ?? valueAt(view.values, field.enabledWhen!.key);
      return same(at, v) || String(at) === String(v);
    });

  const saveable = $derived(fields.some((f) => edits[f.key].mode === "save"));
  const runtimeable = $derived(fields.some((f) => edits[f.key].mode === "runtime"));

  /** A changed field as it is written, with the draft it was written from */
  type Write = { field: Field; sent: Draft; set?: unknown; unset?: true };

  /** The changed fields of one mode as a set and an unset, or null when one doesn't parse */
  const collect = (mode: "save" | "runtime") => {
    const found: Record<string, string> = {};
    const out: Write[] = [];
    for (const field of mode === "save" ? toSave : toApply) {
      const sent = draft[field.key];
      // the default put back: the key comes out, so the default applies and stays the default
      if (defaulted.has(field.key) && same(sent, defaultDraft(field.key))) {
        out.push({ field, sent, unset: true });
        continue;
      }
      const parsed = fromDraft(
        field,
        controls[field.key],
        draft[field.key],
        view.fields[field.key]
      );
      const refused = "error" in parsed ? parsed.error : "unset" in parsed && held[field.key];
      if (refused) found[field.key] = refused;
      else out.push({ field, sent, ...parsed });
    }
    errors = found;
    return Object.keys(found).length ? null : out;
  };

  /**
   * Takes what the daemon now runs into the drafts of the keys just written, so the section
   * shows no change for them and a later save doesn't send them again. A draft edited while the
   * write ran keeps the edit, which shows as a change to what now runs
   */
  const settle = async (writes: Write[]) => {
    if (!writes.length) return;
    await onchanged();
    loaded = { ...loaded };
    for (const { field, sent } of writes) {
      const key = field.key;
      loaded[key] = running[key];
      delete errors[key];
      if (!same(draft[key], sent)) continue;
      draft[key] = running[key];
      defaulted.delete(key);
      written[key] = (written[key] ?? 0) + 1;
    }
    const keys = writes.map((w) => w.field.key);
    moved = moved.filter((key) => !keys.includes(key));
  };

  /**
   * What a write refused for options changed since `before` says, once the view is read again:
   * the options that differ from `before` with `done`, the writes of the same save before it, put
   * in, so one of ours changed again elsewhere is still named. The drafts stay, the edited ones
   * whose running value changed marked
   */
  const changedUnderText = (before: ConfigView, done: Write[]) => {
    let values: unknown = before.values;
    for (const w of done) {
      const key = w.field.key;
      values = withValueAt(values, key, w.unset ? before.fields[key].default : w.set);
    }
    return changedText(changedBetween(values, view));
  };

  /** writes asked for and not yet done */
  let writing = $state(0);
  let last: Promise<unknown> = Promise.resolve();
  /**
   * Runs writes one at a time, to the files or to what runs, so their errors and drafts don't
   * cross; one asked for while another runs, such as Save all during an apply, goes once it is
   * done. A failure is toasted
   */
  const write = <T>(action: () => Promise<Outcome<T>>): Promise<Outcome<T>> => {
    writing += 1;
    const run = last
      .then(action)
      .then((outcome) => {
        if (!outcome.ok) toast(outcome.error, "error");
        return outcome;
      })
      .finally(() => (writing -= 1));
    // a write that threw still lets the next one go; its own caller gets the rejection
    last = run.catch(() => undefined);
    return run;
  };

  /** Saves the changed options to their files; the page's bar saves every section with it */
  export const save = () =>
    write(async () => {
      const writes = collect("save");
      if (!writes?.length) return { ok: true as const, data: null };
      const byFile = new Map<string, Write[]>();
      for (const write of writes) {
        const file = fileOf(view, write.field.key);
        byFile.set(file, [...(byFile.get(file) ?? []), write]);
      }
      const done: Write[] = [];
      let restart: string[] = [];
      // each file is written at the revision the one before it left
      let revision = view.revision;
      for (const [file, list] of byFile) {
        const outcome = await patchFile(
          view,
          file,
          Object.fromEntries(list.filter((w) => !w.unset).map((w) => [w.field.key, w.set])),
          list.filter((w) => w.unset).map((w) => w.field.key),
          revision
        );
        if (!outcome.ok) {
          // the files written before this one keep their change
          const before = view;
          await settle(done);
          if (changedUnder(outcome)) {
            if (!done.length) await onchanged();
            return { ...outcome, error: changedUnderText(before, done) };
          }
          const detail = (outcome.body as { detail?: string | null } | undefined)?.detail;
          errors = Object.fromEntries(
            errorsByKey(
              detail,
              list.map((w) => w.field.key)
            )
          );
          return outcome;
        }
        done.push(...list);
        revision = outcome.data.optionsRevision;
        restart = [...restart, ...outcome.data.restartRequired];
      }
      toast(
        `${section.title}: ${plural(done.length, "setting", "settings")} saved` +
          (restart.length ? `. Restart reseek to apply ${restart.join(", ")}.` : "")
      );
      await settle(done);
      return { ok: true as const, data: null };
    });

  /**
   * How long a runtime change lasts: an expiry for `expiresIn`, "restart" for until reseek stops,
   * null for until removed. Until restart comes first, so a change ends by default with the process
   */
  const EXPIRIES = [
    {
      label: UNTIL_RESTART[0].toUpperCase() + UNTIL_RESTART.slice(1),
      value: "restart",
      words: UNTIL_RESTART
    },
    { label: "For an hour", value: "1h", words: "for an hour" },
    { label: "For a day", value: "1d", words: "for a day" },
    { label: "Until removed", value: null, words: "until removed" }
  ];
  const apply = (expiry: (typeof EXPIRIES)[number]) =>
    write(async () => {
      const writes = collect("runtime");
      if (!writes?.length) return { ok: true as const, data: null };
      const outcome = await patchOverrides(
        view.revision,
        Object.fromEntries(writes.filter((w) => !w.unset).map((w) => [w.field.key, w.set])),
        writes.filter((w) => w.unset).map((w) => w.field.key),
        expiry.value
      );
      if (!outcome.ok && changedUnder(outcome)) {
        const before = view;
        await onchanged();
        return { ...outcome, error: changedUnderText(before, []) };
      }
      if (!outcome.ok) {
        const detail = (outcome.body as { detail?: string | null } | undefined)?.detail;
        errors = Object.fromEntries(
          errorsByKey(
            detail,
            writes.map((w) => w.field.key)
          )
        );
        return outcome;
      }
      toast(
        `${section.title}: ${plural(writes.length, "setting", "settings")} applied ${expiry.words}`
      );
      await settle(writes);
      return { ok: true as const, data: null };
    });

  /** Puts every draft back to what runs */
  export const reset = () => {
    draft = { ...running };
    errors = {};
    moved = [];
    defaulted.clear();
    for (const f of fields) written[f.key] = (written[f.key] ?? 0) + 1;
  };

  /** Whether every change can be saved to a file, which the page's Save all needs */
  export const allSaveable = () => toSave.length === changed.length;

  /** whether the section holds a secret, which Copy as Nix leaves out */
  const holdsSecret = $derived(
    fields.some(
      (f) => view.fields[f.key].secret || view.fields[f.key].entries.some((e) => e.secret)
    )
  );
  const copying = new CopyButton();
  // shown to copy by hand when the browser won't copy it, as over plain http
  let nix = $state<string | null>(null);
  /** the options the last Copy as Nix left out, as their drafts don't parse */
  let skipped = $state<string[]>([]);
  /** `row` without the field at the dotted `key` */
  const withoutKey = (row: unknown, key: string): unknown => {
    if (!row || typeof row !== "object" || Array.isArray(row)) return row;
    const [head, ...rest] = key.split(".");
    if (!(head in row)) return row;
    const { [head]: inner, ...others } = row as Record<string, unknown>;
    return rest.length ? { ...others, [head]: withoutKey(inner, rest.join(".")) } : others;
  };
  /** A table's rows, a list of them or a map of named ones, without the fields at `keys` */
  const rowsWithout = (value: unknown, keys: string[]): unknown => {
    const strip = (row: unknown) => keys.reduce(withoutKey, row);
    if (Array.isArray(value)) return value.map(strip);
    if (!value || typeof value !== "object") return value;
    return Object.fromEntries(Object.entries(value).map(([name, row]) => [name, strip(row)]));
  };
  const copyNix = async () => {
    const left: string[] = [];
    const entries = fields.flatMap((f): [string, unknown][] => {
      const info = view.fields[f.key];
      // a secret is left out whatever its draft holds: typed, unset or hidden
      if (info.secret) return [];
      const parsed = fromDraft(f, controls[f.key], draft[f.key], info);
      if ("error" in parsed) left.push(f.label);
      if (!("set" in parsed) || parsed.set === null) return [];
      const hidden = info.entries.filter((e) => e.secret).map((e) => e.key);
      return [[f.key, rowsWithout(parsed.set, hidden)]];
    });
    skipped = left;
    const text = asNixSettings(entries);
    if (!(await copying.copy(text))) nix = text;
  };
</script>

<Card
  title={section.title}
  id={section.id}
  data-section={section.id}
  class="scroll-mt-gutter"
  hidden={!found.length}>
  {#snippet action()}
    <div class="flex items-center gap-2">
      {#if section.full}
        <a href={href(section.full)} class="text-xs text-accent hover:underline">
          Show in Settings
        </a>
      {/if}
      {#if holdsSecret}<span class="text-xs text-fg-muted">Secrets are left out</span>{/if}
      <Button icon="start" variant="ghost" size="sm" class="text-fg-muted" onclick={copyNix}>
        <CopyIcon copied={copying.copied} />
        {copying.copied ? "Copied" : "Copy as Nix"}
      </Button>
    </div>
  {/snippet}
  {#if skipped.length}
    <p class="text-xs text-warning-soft-fg">Left out as not valid: {listText(skipped)}</p>
  {/if}
  {#if section.extra}<section.extra />{/if}
  {#if wantsDesktop}<DesktopPermission />{/if}
  {#if nix}
    <div class="flex flex-col gap-1">
      <p class="text-xs text-fg-muted">
        The browser blocked copying. Copy the text below.
        <Button variant="link" class="ml-1" onclick={() => (nix = null)}>Close</Button>
      </p>
      <Textarea class="field-sizing-content max-h-64 font-mono text-xs" readonly value={nix} />
    </div>
  {/if}
  <div data-edge class="-mx-5 divide-y border-y">
    {#each fields as field, i (field.key)}
      {#if opensHeading(field, i)}
        <h4
          class="flex h-8 items-center bg-surface-muted/50 px-5 text-xs leading-none font-medium text-fg-muted">
          {field.heading}
        </h4>
      {/if}
      <!-- the search hides a row rather than unmounting it, so an edit in progress is kept -->
      <div class={[!found.includes(field) && "hidden"]}>
        <FieldRow
          {field}
          generation={written[field.key] ?? 0}
          info={view.fields[field.key]}
          control={controls[field.key]}
          edit={edits[field.key]}
          values={view.values}
          bind:draft={draft[field.key]}
          changed={changed.includes(field)}
          moved={moved.includes(field.key)}
          unused={!enabled(field)}
          error={errors[field.key]}
          custom={custom(field.key)}
          ondefault={() => toDefault(field.key)}
          held={held[field.key]}>
          {#snippet extra()}
            {#if field.key === "web.authentication.oidc"}
              <OidcTest names={Object.keys(valueAt(view.values, field.key) ?? {})} />
            {:else if
              field.key === "soulseek.description" ||
              field.key === "soulseek.picture" ||
              field.key.startsWith("soulseek.interests.")
            }
              <a href={href("/profile")} class="text-xs text-accent hover:underline">
                Edit on the profile page
              </a>
            {:else if
              field.key === "transfers.groups.order" ||
              field.key === "transfers.groups.user_defined"
            }
              <a href={href("/users?tab=groups")} class="text-xs text-accent hover:underline">
                Edit on the groups page
              </a>
            {:else if field.key === "shares.directories"}
              <AddShare explain={false} />
            {:else if field.key === "search.filter_presets"}
              <span class="text-xs text-fg-muted">
                Presets can also be saved and removed from search results
              </span>
            {/if}
          {/snippet}
        </FieldRow>
      </div>
    {/each}
  </div>
  {#if saveable || runtimeable}
    <!-- the section's own actions; the page's bar, pinned to the window, counts every section -->
    <div
      class={[
        "-mx-2 -mb-2 flex flex-wrap items-center gap-inline rounded-card border py-2 pr-2 pl-4 transition-[border-color,background-color] duration-(--motion-fast)",
        changed.length ? "border-accent/40 bg-accent-soft/30" : "border-transparent"
      ]}>
      <span class="text-sm text-fg-muted tabular-nums" aria-live="polite">
        {changed.length ? `${plural(changed.length, "setting", "settings")} changed` : "No changes"}
      </span>
      <div class="ml-auto flex flex-wrap items-center gap-inline">
        {#if changed.length}
          <Button variant="ghost" onclick={reset}>Reset</Button>
        {/if}
        {#if runtimeable}
          <Menu.Root>
            <Menu.Trigger disabled={!toApply.length || writing > 0}>
              {#snippet child({ props })}
                <Button icon="end" {...props} variant="outline">
                  Apply at runtime <ChevronDownIcon />
                </Button>
              {/snippet}
            </Menu.Trigger>
            <Menu.Content align="end">
              {#each EXPIRIES as expiry (expiry.label)}
                <Menu.Item onSelect={() => apply(expiry)}>{expiry.label}</Menu.Item>
              {/each}
            </Menu.Content>
          </Menu.Root>
        {/if}
        {#if saveable}
          <Button disabled={!toSave.length || writing > 0} onclick={save}>Save</Button>
        {/if}
      </div>
    </div>
  {/if}
</Card>
