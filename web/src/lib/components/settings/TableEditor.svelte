<script lang="ts">
  import PlusIcon from "@lucide/svelte/icons/plus";
  import Trash2Icon from "@lucide/svelte/icons/trash-2";
  import { tick, untrack } from "svelte";
  import { SvelteSet } from "svelte/reactivity";

  import type { Schemas } from "#lib/api/client.js";
  import Button from "#lib/components/ui/Button.svelte";
  import Disclosure from "#lib/components/ui/Disclosure.svelte";
  import EmptyRow from "#lib/components/ui/EmptyRow.svelte";
  import Input from "#lib/components/ui/Input.svelte";
  import Select from "#lib/components/ui/Select.svelte";
  import Switch from "#lib/components/ui/Switch.svelte";
  import Textarea from "#lib/components/ui/Textarea.svelte";
  import Tooltip from "#lib/components/ui/Tooltip.svelte";
  import AudiencePicker from "#lib/components/users/groups/AudiencePicker.svelte";
  import type { Draft } from "#lib/config/fields.js";
  import { helpParts, helpText } from "#lib/config/help.js";
  import { type Control, type Field, placeholderIn } from "#lib/config/sections.js";
  import {
    cellOf,
    type Column,
    columnsOf,
    defaultText,
    draftOf,
    emptyValue,
    groupsOf,
    holdsEmpty,
    isHidden,
    isNumeric,
    type Row,
    rowErrors,
    rowProblems,
    rowsOf,
    typedCell,
    withCell
  } from "#lib/config/tables.js";
  import { viewport } from "#lib/ui/viewport.svelte.js";

  import OptionalText from "./OptionalText.svelte";

  // an option that holds rows: a table of a line each while a row's fields fit one, past that each
  // row a section of its own that opens. Its fields come from the daemon's description of the
  // option, so a new field shows without a change here. The draft stays the option's whole value
  type Props = {
    field: Field;
    control: Control;
    /** the fields of a row, as the daemon describes them */
    entries: Schemas["EntryView"][];
    /** the groups a cell of groups picks from */
    choices: string[];
    draft: Draft;
    disabled: boolean;
    /** an id the help line carries, for aria-describedby */
    described: string;
    /** what the daemon said about the option, which may name rows */
    error: string | undefined;
  };

  let {
    field,
    control,
    entries,
    choices,
    draft = $bindable(),
    disabled,
    described,
    error
  }: Props = $props();

  /** the most fields a row may have and still fit a line */
  const MOST_ON_A_LINE = 4;

  const columns = $derived(columnsOf(field, entries));
  const onALine = $derived(columns.length <= MOST_ON_A_LINE);
  const groups = $derived(groupsOf(columns));
  const named = $derived(control === "map");
  const nameLabel = $derived(field.rowName ?? "Name");

  /** the id the next row read or added takes, so a row keeps its element while others change */
  let next = 0;
  const read = () => {
    const held = rowsOf(control, String(draft), next);
    next += held.length;
    return held;
  };
  let rows = $state.raw<Row[]>(untrack(read));
  /**
   * the row that is always there. Taken from the rows as read, so one only typed under its name
   * can still be renamed or removed
   */
  const fixedOf = (held: Row[]) =>
    field.fixedRow && held.find((row) => row.name === field.fixedRow?.name)?.id;
  let fixed = $state(untrack(() => fixedOf(rows)));
  /** the fields of `row`'s form, under their headings */
  const groupsIn = (row: Row) =>
    row.id === fixed
      ? groupsOf(columns.filter((c) => c.key.startsWith(`${field.fixedRow?.prefix}.`)))
      : groups;
  /** the draft as this control last wrote it; any other value came from outside */
  let written = untrack(() => draft);
  $effect(() => {
    if (draft === written) return;
    untrack(() => {
      written = draft;
      rows = read();
      fixed = fixedOf(rows);
    });
  });

  /** rows added since the control started, which open by themselves */
  const added = new SvelteSet<number>();
  /** the rows of a wide table shown open, as their sections' toggles leave them */
  const opened = new SvelteSet<number>();
  /** the rows already opened for a problem, so one closed since stays closed while it lasts */
  const troubled = new Set<number>();
  /** what each secret cell held before it was typed in, to go back to when it is emptied */
  const before = new Map<string, unknown>();
  let root = $state<HTMLElement | null>(null);

  const problems = $derived(rowProblems(control, rows, columns));
  const said = $derived(rowErrors(field.key, control, rows, error));
  /** the daemon's and a refused save's messages that name no row, which go over the table */
  const unplaced = $derived(said.rest.filter((m) => ![...problems.values()].includes(m)));
  /** A row just added says nothing about its empty name until a save has been refused */
  const fresh = (row: Row) => added.has(row.id) && !row.name.trim() && !error;
  const trouble = (row: Row) =>
    fresh(row) ? undefined : (problems.get(row.id) ?? said.byRow.get(row.id));
  // a row opens as it gains a problem, and then stays as its toggle leaves it
  $effect(() => {
    for (const row of rows) {
      if (!trouble(row)) troubled.delete(row.id);
      else if (!troubled.has(row.id)) {
        troubled.add(row.id);
        opened.add(row.id);
      }
    }
  });
  /** what the daemon says now of a row, by its name */
  const noteOf = (row: Row) => field.rowNote?.(row.name.trim());

  const commit = (next: Row[]) => {
    rows = next;
    written = draftOf(control, rows);
    draft = written;
  };
  const change = (row: Row, changed: Row) =>
    commit(rows.map((r) => (r.id === row.id ? changed : r)));
  const setCell = (row: Row, column: Column, cell: unknown) =>
    change(row, withCell(row, column.key, cell, holdsEmpty(column)));

  const typeSecret = (row: Row, column: Column, text: string) => {
    const slot = `${row.id}:${column.key}`;
    if (!before.has(slot)) before.set(slot, cellOf(row, column.key));
    setCell(row, column, text || before.get(slot));
  };

  /** Focuses the first control of the row with `id`, or the Add button when there is no row */
  const focusRow = async (id: number | undefined) => {
    await tick();
    const place = id === undefined ? null : root?.querySelector(`[data-row="${id}"]`);
    const target = (place ?? root)?.querySelector<HTMLElement>(
      place ? "input, textarea, [role=combobox]" : "[data-add]"
    );
    target?.focus();
  };

  const add = () => {
    const id = next++;
    added.add(id);
    opened.add(id);
    commit([...rows, { id, name: "", value: emptyValue(columns) }]);
    void focusRow(id);
  };

  const remove = (row: Row) => {
    const at = rows.indexOf(row);
    commit(rows.filter((r) => r !== row));
    void focusRow((rows[at] ?? rows[at - 1])?.id);
  };

  /** How a row is named to assistive technology and on its section */
  const nameOf = (row: Row, i: number) => row.name.trim() || `row ${i + 1}`;
  const lines = (cell: unknown) => (Array.isArray(cell) ? cell.join("\n") : "");
  const fromLines = (text: string) =>
    text
      .split("\n")
      .map((line) => line.trim())
      .filter(Boolean);

  /** A hairline before every column but the first, where the cells sit side by side */
  const parted = (at: number) => (named || at > 0) && "md:border-l";

  /** A line under a row of the table, lined up with the row's first cell */
  const UNDER_ROW = "px-5 pb-1.5";

  /** A cell's control: plain text in its row, a tint under the pointer and a border in focus */
  const INLINE =
    "h-control-sm rounded-none border-transparent bg-transparent px-2 shadow-none hover:border-transparent hover:bg-hover focus-visible:bg-surface";

  /** An open row's field: its label over its control */
  const FIELD = "flex min-w-0 flex-col gap-1";
  const FIELD_LABEL = "w-fit text-xs font-medium";
</script>

{#snippet nameCell(row: Row, i: number, inline: boolean)}
  <Input
    class={inline ? `${INLINE} font-mono` : "font-mono"}
    aria-label={`${nameLabel} of row ${i + 1}`}
    aria-invalid={trouble(row) ? true : undefined}
    value={row.name}
    oninput={(e) => change(row, { ...row, name: e.currentTarget.value })}
    disabled={disabled || row.id === fixed} />
{/snippet}

{#snippet cell(row: Row, i: number, column: Column, inline: boolean)}
  {const held = $derived(cellOf(row, column.key))}
  {const label = $derived(`${column.label} of ${nameOf(row, i)}`)}
  {const placeholder = $derived(placeholderIn(column, row.id === fixed))}
  {#if column.kind === "bool"}
    <Switch
      class={inline ? "mx-2 mt-2" : "my-1.5"}
      aria-label={label}
      checked={(held ?? column.default) === true}
      onCheckedChange={(v) => setCell(row, column, v)}
      {disabled} />
  {:else if column.kind === "select"}
    <Select
      class={inline ? INLINE : "w-full"}
      aria-label={label}
      bind:value={() => String(held ?? ""), (v) => setCell(row, column, v)}
      options={[
        {
          value: "",
          label: column.default ? `Default (${column.default})` : (placeholder ?? "Default")
        },
        ...column.choices.map((c) => ({ value: c, label: c }))
      ]}
      {disabled} />
  {:else if column.kind === "groups"}
    <!-- a row says who among the groups; everyone is no row at all -->
    <AudiencePicker
      class={inline ? "border-transparent bg-transparent shadow-none" : "w-fit min-w-40"}
      value={Array.isArray(held) ? held.map(String) : []}
      {choices}
      {label}
      everyone={false}
      {disabled}
      onchange={(picked) => setCell(row, column, picked)} />
  {:else if column.kind === "optional-text"}
    <OptionalText
      empty={column.empty ?? "Empty"}
      {placeholder}
      aria-label={label}
      bind:value={
        () => (held === undefined || held === null ? null : String(held)),
        (text) => setCell(row, column, text)
      }
      {disabled} />
  {:else if column.kind === "list"}
    <Textarea
      class={[
        inline && INLINE,
        "field-sizing-content h-auto max-h-40 min-h-control resize-none py-1.5 font-mono text-xs leading-5"
      ]}
      spellcheck="false"
      aria-label={label}
      placeholder={defaultText(column) || "One per line"}
      value={lines(held)}
      oninput={(e) => setCell(row, column, fromLines(e.currentTarget.value))}
      {disabled} />
  {:else if column.kind === "secret"}
    <Input
      class={inline ? INLINE : undefined}
      type="password"
      autocomplete="new-password"
      aria-label={label}
      placeholder={isHidden(held) ? "Type a new value to replace it" : ""}
      value={isHidden(held) ? "" : String(held ?? "")}
      oninput={(e) => typeSecret(row, column, e.currentTarget.value)}
      {disabled} />
  {:else}
    <Input
      class={[inline && INLINE, isNumeric(column) ? "tabular-nums" : "font-mono"]}
      inputmode={
        column.kind === "integer" ? "numeric" : column.kind === "number" ? "decimal" : undefined
      }
      aria-label={label}
      placeholder={defaultText(column) || placeholder}
      value={String(held ?? "")}
      oninput={(e) => setCell(row, column, typedCell(column, e.currentTarget.value))}
      {disabled} />
  {/if}
{/snippet}

{#snippet removeButton(row: Row, i: number)}
  {#if row.id !== fixed}
    <Tooltip text={`Remove ${nameOf(row, i)}`}>
      {#snippet child({ props })}
        <Button
          {...props}
          variant="ghost"
          size="icon-sm"
          class="row-action"
          aria-label={`Remove ${nameOf(row, i)}`}
          onclick={() => remove(row)}>
          <Trash2Icon />
        </Button>
      {/snippet}
    </Tooltip>
  {/if}
{/snippet}

{#snippet complaint(row: Row)}
  {#if trouble(row)}
    <p class="text-xs text-danger" role="alert">{trouble(row)}</p>
  {/if}
{/snippet}

{#snippet note(row: Row)}
  {const said = $derived(noteOf(row))}
  {#if said}
    <Tooltip text={said.detail}>
      {#snippet child({ props })}
        <p {...props} class="w-fit text-xs text-warning-soft-fg">{said.text}</p>
      {/snippet}
    </Tooltip>
  {/if}
{/snippet}

<div
  bind:this={root}
  id={field.key}
  role="group"
  aria-label={field.label}
  aria-describedby={described}
  class="flex min-w-0 flex-col gap-2">
  {#each unplaced as message (message)}
    <p class="text-xs text-danger" role="alert">{message}</p>
  {/each}
  {#if !rows.length}
    <EmptyRow text="None yet" class="p-0 text-left" />
  {:else if onALine}
    <!-- the whole width, rows parted by hairlines; on a phone each row stacks, its cells under
         their labels -->
    <table
      class="-mx-5 w-[calc(100%+2.5rem)] border-y bg-field max-md:[&_td]:px-5 md:[&_td:first-child_input]:pl-5 [&_th:first-child]:pl-5">
      <thead class="max-md:sr-only">
        <tr class="border-b text-left text-xs font-medium text-fg-muted">
          {#if named}<th scope="col" class="px-2 py-1 font-medium">{nameLabel}</th>{/if}
          {#each columns as column, at (column.key)}
            <Tooltip text={helpText(column.doc)}>
              {#snippet child({ props })}
                <th {...props} scope="col" class={["px-2 py-1 font-medium", parted(at)]}>
                  {column.label}
                </th>
              {/snippet}
            </Tooltip>
          {/each}
          {#if !disabled}
            <th scope="col" class="box-content w-control-sm p-0 pr-3">
              <span class="sr-only">Remove</span>
            </th>
          {/if}
        </tr>
      </thead>
      <tbody>
        {#each rows as row, i (row.id)}
          <tr
            data-row={row.id}
            class="group border-b align-top last:border-b-0 max-md:flex max-md:flex-col max-md:gap-2 max-md:py-2">
            {#if named}
              <td class="max-md:flex max-md:flex-col max-md:gap-1">
                <span class="text-xs font-medium text-fg-muted md:hidden">{nameLabel}</span>
                {@render nameCell(row, i, true)}
              </td>
            {/if}
            {#each columns as column, at (column.key)}
              <td class={["max-md:flex max-md:flex-col max-md:gap-1", parted(at)]}>
                <span class="text-xs font-medium text-fg-muted md:hidden">{column.label}</span>
                {@render cell(row, i, column, true)}
              </td>
            {/each}
            {#if !disabled}
              <!-- a cell of its own, so the button never covers the field before it -->
              <td class="box-content w-control-sm p-0 pr-3 max-md:self-end">
                {@render removeButton(row, i)}
              </td>
            {/if}
          </tr>
          {#if trouble(row)}
            <tr>
              <td colspan={columns.length + 2} class={UNDER_ROW}>{@render complaint(row)}</td>
            </tr>
          {/if}
          {#if noteOf(row)}
            <tr>
              <td colspan={columns.length + 2} class={UNDER_ROW}>{@render note(row)}</td>
            </tr>
          {/if}
        {/each}
      </tbody>
    </table>
  {:else}
    <ul class="-mx-5 flex flex-col divide-y border-y bg-field">
      {#each rows as row, i (row.id)}
        <li data-row={row.id} class="group relative">
          <!-- a row opens when added or when it gains a problem, and then stays as its toggle leaves it -->
          <!-- a form of its own shape, fields that go together under a heading with each label
               over its control, so it does not read as more of the page's settings -->
          <Disclosure
            bind:open={
              () => opened.has(row.id),
              (open) => (open ? opened.add(row.id) : opened.delete(row.id))
            }
            trigger={`py-2 pl-5 font-medium hover:bg-hover ${disabled ? "pr-5" : "pr-12"}`}
            panel="divide-y border-t bg-surface">
            {#snippet label()}
              <span class="min-w-0 font-mono wrap-anywhere">{row.name.trim() || "Unnamed"}</span>
            {/snippet}
            {#if trouble(row) || noteOf(row)}
              <div class="flex flex-col gap-1 px-5 py-3">
                {@render complaint(row)}
                {@render note(row)}
              </div>
            {/if}
            {#each groupsIn(row) as group, at (group.title)}
              <div
                class={[
                  "grid grid-cols-[minmax(0,1fr)] gap-x-6 gap-y-3 px-5 py-4",
                  group.title !== null && "md:grid-cols-[9rem_minmax(0,1fr)]"
                ]}>
                {#if group.title !== null}
                  <h4 class="text-sm font-medium text-fg-muted">{group.title}</h4>
                {/if}
                <div
                  class="grid grid-cols-[minmax(0,1fr)] items-start gap-x-4 gap-y-3 sm:grid-cols-2">
                  {#if at === 0}
                    <div class={FIELD}>
                      <span class={FIELD_LABEL}>{nameLabel}</span>
                      {@render nameCell(row, i, false)}
                    </div>
                  {/if}
                  {#each group.columns as column (column.key)}
                    {const help = $derived(helpParts(column.doc))}
                    <div class={FIELD}>
                      {#if viewport.phone}
                        <!-- no pointer to hover with, and room for the words -->
                        <span class={FIELD_LABEL}>{column.label}</span>
                        <p class="text-xs text-pretty wrap-anywhere text-fg-muted">
                          {#each help as part, n (n)}
                            {#if part.code}
                              <code class="font-mono wrap-anywhere">
                                {part.text}
                              </code>
                            {:else}
                              {part.text}
                            {/if}
                          {/each}
                        </p>
                      {:else}
                        <Tooltip text={helpText(column.doc)} dense spoken>
                          {#snippet child({ props })}
                            <span {...props} class={[FIELD_LABEL, "cursor-help"]}>
                              {column.label}
                            </span>
                          {/snippet}
                        </Tooltip>
                      {/if}
                      {@render cell(row, i, column, false)}
                    </div>
                  {/each}
                </div>
              </div>
            {/each}
          </Disclosure>
          {#if !disabled}
            <!-- beside the name and outside the summary, where a press would also toggle the row -->
            <div class="absolute top-1 right-3">{@render removeButton(row, i)}</div>
          {/if}
        </li>
      {/each}
    </ul>
  {/if}
  {#if !disabled}
    <Button
      icon="start"
      data-add
      variant="outline"
      size="sm"
      class="self-start"
      aria-label={`Add to ${field.label}`}
      onclick={add}>
      <PlusIcon />Add
    </Button>
  {/if}
</div>
