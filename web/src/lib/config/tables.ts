import type { Schemas } from "#lib/api/client.js";

// vite's config reaches this file through the demo, and its native loader needs the extension
import { boundsProblem, countProblem, takesCount } from "./bounds.ts";
import type { ColumnField, Control, Field } from "./sections";

/** What a table's cell edits, from the kind the daemon reports for the field */
export type CellKind =
  | "text"
  | "optional-text"
  | "secret"
  | "integer"
  | "number"
  | "bool"
  | "select"
  | "list"
  | "groups";

/** A field of a table's rows, as a column or a labeled input */
export type Column = Omit<ColumnField, "control"> & {
  /** what the field is, in the daemon's words */
  doc: string;
  kind: CellKind;
  /** the names a select offers */
  choices: string[];
  /** what a row holds while the field is not set, null for nothing */
  default: unknown;
};

/** A value's fields as they are held while edited */
type Fields = Record<string, unknown>;

/** A row being edited. A list's rows have no name */
export type Row = { id: number; name: string; value: Fields };

/** What saving a table writes, or why it can't */
type Parsed = { set: unknown } | { error: string };

/** What a secret the daemon holds is shown as */
export const REDACTED = "*****";

const kindOf = (entry: Schemas["EntryView"]): CellKind => {
  if (entry.secret) return "secret";
  if (entry.choices) return "select";
  if (entry.kind === "bool") return "bool";
  if (entry.kind === "integer") return "integer";
  if (entry.kind === "float") return "number";
  return typeof entry.kind === "object" ? "list" : "text";
};

/**
 * The columns of a table: the fields the daemon reports for its rows, as the form describes them
 * and in its order, then any it does not describe
 */
export const columnsOf = (field: Field, entries: Schemas["EntryView"][]): Column[] => {
  const described = field.columns ?? [];
  if (!entries.length) {
    // the daemon names no field for a row that is one value
    const { control, ...own } = described.at(0) ?? { key: "", label: "Value" };
    return [{ ...own, doc: "", kind: control ?? "text", choices: [], default: null }];
  }
  const place = new Map(described.map((column, i) => [column.key, i]));
  const at = (entry: Schemas["EntryView"]) => place.get(entry.key) ?? described.length;
  return entries
    .toSorted((a, b) => at(a) - at(b))
    .map((entry) => {
      const { control, ...own } = described.at(at(entry)) ?? { key: entry.key, label: entry.key };
      return {
        ...own,
        doc: entry.doc,
        kind: control ?? kindOf(entry),
        choices: entry.choices ?? [],
        default: entry.default
      };
    });
};

/** Fields of a row that go together on its form; no title when the option names no headings */
export type ColumnGroup = { title: string | null; columns: Column[] };

/**
 * `columns` under their headings. A field with none, as one the daemon gained since, goes in a
 * last group of its own, so it still shows
 */
export const groupsOf = (columns: Column[]): ColumnGroup[] => {
  if (columns.every((column) => !column.heading)) return [{ title: null, columns }];
  const groups = Map.groupBy(columns, (column) => column.heading ?? "Other");
  return [...groups].map(([title, members]) => ({ title, columns: members }));
};

/** A column's default as a cell shows it while empty */
export const defaultText = (column: Column): string => {
  const held = column.default;
  if (Array.isArray(held)) return held.join(", ");
  return held === null || held === undefined ? "" : String(held);
};

/** Whether a field held as `value` is not set: nothing, or a table with no field in it */
const isUnset = (value: unknown) =>
  value === null ||
  value === undefined ||
  (typeof value === "object" && !Array.isArray(value) && !Object.keys(value).length);

/**
 * `value` with its keys in order and without the fields not set, so two drafts that say the same
 * read the same. A row with no field set stays, as an empty one
 */
const settled = (value: unknown): unknown => {
  if (Array.isArray(value)) return value.map(settled);
  if (!value || typeof value !== "object") return value;
  return Object.fromEntries(
    Object.entries(value)
      .map(([key, inner]) => [key, settled(inner)] as const)
      .filter(([, inner]) => !isUnset(inner))
      .sort(([a], [b]) => (a < b ? -1 : 1))
  );
};

/** The draft of a table: a list's elements, or a map's entries as name and value pairs */
export const tableDraft = (control: Control, value: unknown): string => {
  if (control === "table-list") return JSON.stringify(settled(value ?? []));
  const entries = Object.entries(value ?? {});
  return JSON.stringify(entries.map(([name, inner]) => [name, settled(inner)]));
};

/** The rows a draft holds, numbered from `first` */
export const rowsOf = (control: Control, draft: string, first = 0): Row[] => {
  const held = JSON.parse(draft) as unknown[];
  return held.map((held, i) => {
    const [name, value] = control === "map" ? (held as [string, Fields]) : ["", held as Fields];
    return { id: first + i, name, value };
  });
};

/** The draft that holds `rows` */
export const draftOf = (control: Control, rows: Row[]): string =>
  JSON.stringify(
    rows.map((row) => (control === "map" ? [row.name, settled(row.value)] : settled(row.value)))
  );

/** What a row just added holds: no fields, or nothing for a row that is one value */
export const emptyValue = (columns: Column[]): Fields =>
  (columns[0].key === "" ? (columns[0].kind === "groups" ? [] : "") : {}) as Fields;

/** The value of a row's field, the whole value for a row that is one value */
export const cellOf = (row: Row, key: string): unknown =>
  key === ""
    ? row.value
    : key.split(".").reduce<unknown>((at, part) => (at as Fields | undefined)?.[part], row.value);

/** `fields` without a table that is left empty at `parts`, or with `cell` there */
const put = (fields: Fields, [part, ...rest]: string[], cell: unknown): Fields => {
  const inner = rest.length ? put((fields[part] ?? {}) as Fields, rest, cell) : cell;
  const others = Object.fromEntries(Object.entries(fields).filter(([key]) => key !== part));
  return isUnset(inner) ? others : { ...others, [part]: inner };
};

/**
 * Whether an empty value in a cell of `column` is one of its own, rather than not set. A list that
 * is empty by default is one, as the daemon reports it as `[]`
 */
export const holdsEmpty = (column: Column) =>
  column.kind === "optional-text" ||
  column.kind === "groups" ||
  (column.kind === "list" && Array.isArray(column.default) && !column.default.length);

/**
 * `row` with its field `key` holding `cell`. Nothing left in a cell takes the field out, so the
 * daemon's default for it applies; with `keepEmpty` only null does
 */
export const withCell = (row: Row, key: string, cell: unknown, keepEmpty = false): Row => {
  const emptied =
    cell === null || (!keepEmpty && (cell === "" || (Array.isArray(cell) && !cell.length)));
  const held = emptied ? undefined : cell;
  if (key === "") return { ...row, value: (held ?? "") as Fields };
  return { ...row, value: put(row.value, key.split("."), held) };
};

/** Whether a cell holds a number, whole or not */
export const isNumeric = (column: Column) => column.kind === "integer" || column.kind === "number";

/** Whether a cell shows a secret the daemon holds and does not send */
export const isHidden = (cell: unknown) => cell === REDACTED;

/** What a cell of `column` holds for `text`: a number where it takes one, else the text as typed */
export const typedCell = (column: Column, text: string): number | string => {
  if (!isNumeric(column) && !takesCount(column)) return text;
  const n = Number(text);
  return text.trim() === "" || !Number.isFinite(n) ? text : n;
};

/** Why a number typed into a cell of `column` can't be saved, null when it can */
const numberProblem = (column: Column, cell: unknown): string | null => {
  if (cell === undefined || cell === null) return null;
  if (!isNumeric(column))
    return takesCount(column) && typeof cell === "number" ? countProblem(column, cell) : null;
  if (typeof cell !== "number") return "must be a number";
  return column.kind === "integer" ? countProblem(column, cell) : boundsProblem(column, cell);
};

/** What is wrong with each row that a person can fix before saving, by its id */
export const rowProblems = (control: Control, rows: Row[], columns: Column[]) => {
  const problems = new Map<number, string>();
  const named = new Map<string, number>();
  for (const { name } of rows) named.set(name.trim(), (named.get(name.trim()) ?? 0) + 1);
  for (const row of rows) {
    const [number] = columns.flatMap((column) => {
      const problem = numberProblem(column, cellOf(row, column.key));
      return problem ? [`${column.label} ${problem}`] : [];
    });
    if (control === "map" && !row.name.trim()) problems.set(row.id, "Give this row a name");
    else if (control === "map" && named.get(row.name.trim())! > 1)
      problems.set(row.id, "Another row has this name");
    else if (control === "table-list" && !Object.keys(row.value).length)
      problems.set(row.id, "This row is empty");
    else if (number) problems.set(row.id, number);
  }
  return problems;
};

/** What saving a table's draft writes, or the first thing wrong with one of its rows */
export const tableValue = (control: Control, draft: string, columns: Column[]): Parsed => {
  const rows = rowsOf(control, draft);
  const [problem] = rowProblems(control, rows, columns).values();
  if (problem) return { error: problem };
  if (control === "table-list") return { set: rows.map((row) => row.value) };
  return { set: Object.fromEntries(rows.map((row) => [row.name.trim(), row.value])) };
};

/**
 * The daemon's messages about a table, by the row each names, which it does by the field's path
 * under `key`; what names no row is in `rest`
 */
export const rowErrors = (
  key: string,
  control: Control,
  rows: Row[],
  error: string | undefined
) => {
  const byRow = new Map<number, string>();
  const rest: string[] = [];
  for (const message of error?.split("; ").filter(Boolean) ?? []) {
    // a name may start another's, `a` and `a.b`, so the longest name a message holds is its row
    const row = rows
      .filter((row, i) => {
        if (control !== "map") return message.includes(`${key}[${i}]`);
        const path = `${key}.${row.name.trim()}`;
        return message.includes(`${path}.`) || message.includes(`${path} `);
      })
      .reduce<Row | undefined>(
        (longest, row) =>
          longest && longest.name.trim().length >= row.name.trim().length ? longest : row,
        undefined
      );
    if (row) byRow.set(row.id, [byRow.get(row.id), message].filter(Boolean).join(" "));
    else rest.push(message);
  }
  return { byRow, rest };
};
