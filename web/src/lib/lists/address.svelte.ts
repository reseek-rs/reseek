import { goto } from "$app/navigation";
import { untrack } from "svelte";

import { href } from "#lib/nav.js";

import { type Place, placeIn, withPlace } from "./pages";

/**
 * A filter a list keeps in its address under `name`. `write` gives "" for the filter off, which
 * leaves it out, and `read` gives back that same value for a name the address lacks
 */
export type Field<V> = {
  name: string;
  read: (raw: string | null) => V;
  // a method, so a field of any value is one of `Fields`
  write(value: V): string;
};

/** Text typed in a filter box, without the spaces around it */
export const textField = (name: string): Field<string> => ({
  name,
  read: (raw) => raw?.trim() ?? "",
  write: (value) => value.trim()
});

/** A filter that is on or off, written as `on` while on */
export const flagField = (name: string, on = "1"): Field<boolean> => ({
  name,
  read: (raw) => raw === on,
  write: (value) => (value ? on : "")
});

/** One of `values`, or "" for any; anything else the address holds reads as any */
export const choiceField = <V extends string>(
  name: string,
  values: readonly V[]
): Field<V | ""> => ({
  name,
  read: (raw) => values.find((v) => v === raw) ?? "",
  write: (value) => value
});

/** Any number of values, joined with commas, each read once; given `values`, only those are read */
export const listField = <V extends string = string>(
  name: string,
  values?: readonly V[]
): Field<V[]> => ({
  name,
  read: (raw) => [
    ...new Set(
      (raw ?? "")
        .split(",")
        .flatMap((part) => (values ? values.filter((v) => v === part) : part ? [part as V] : []))
    )
  ],
  write: (value) => value.join(",")
});

/** The fields of a list's address, by the name the list gives each value */
export type Fields = Record<string, Field<unknown>>;

/** What the fields of a list's address hold, and the page shown */
export type Address<F extends Fields> = {
  [K in keyof F]: F[K] extends Field<infer V> ? V : never;
} & Place;

/** The list's address as `query` holds it: what a link leaves out is off, on the first page */
export const readAddress = <F extends Fields>(query: URLSearchParams, fields: F): Address<F> =>
  ({
    ...Object.fromEntries(
      Object.entries(fields).map(([key, field]) => [key, field.read(query.get(field.name))])
    ),
    ...placeIn(query)
  }) as Address<F>;

/** `query` with the list's address written as `at` says, what is off left out */
export const writeAddress = <F extends Fields>(
  query: URLSearchParams,
  fields: F,
  at: Address<F>
): URLSearchParams => {
  const next = withPlace(query, at);
  for (const [key, field] of Object.entries(fields)) {
    const value = field.write((at as Record<string, unknown>)[key]);
    if (value) next.set(field.name, value);
    else next.delete(field.name);
  }
  return next;
};

/**
 * Shows the route `path` at the address `query`, in place of the one shown, so Back leaves the
 * list rather than stepping through each filter
 */
export const showAddress = (path: string, query: URLSearchParams) =>
  goto(href(`${path}${query.size ? `?${query}` : ""}`), { replace: true, reset: false });

/**
 * A list's filters and page as its address holds them. A change shows at once and is written
 * into the address, which is followed when a link or Back moves it. The address giving back a
 * change made before a later one is not taken, so neither a quick run of changes nor filters
 * cleared one after another lose any. A value the address gives back equal to the one shown
 * stays the same value, so a list filtered on it is not filtered again. Make it while the
 * component is being set up
 */
export class ListAddress<F extends Fields> {
  /** the filters and the page shown */
  readonly at: Address<F>;
  #fields: F;
  #query: () => URLSearchParams;
  #show: (query: URLSearchParams) => void;
  /** a change written that the address has not given back yet */
  #asked = $state.raw<Address<F> | null>(null);
  /** the changes written, oldest first, as `#key` gives them, until the address gives each back */
  #sent: string[] = [];

  /** `query` gives the address, and `show` puts another in its place */
  constructor(fields: F, query: () => URLSearchParams, show: (query: URLSearchParams) => void) {
    this.#fields = fields;
    this.#query = query;
    this.#show = show;
    const held = $derived(readAddress(query(), fields));
    // the last value given, which only this derived reads and writes
    let shown: Address<F> | null = null;
    this.at = $derived.by(() => (shown = this.#kept(shown, this.#asked ?? held)));
    $effect.pre(() => {
      const key = this.#key(held);
      untrack(() => {
        const own = this.#sent.indexOf(key);
        // a link or Back
        if (own < 0) {
          this.#sent.length = 0;
          this.#asked = null;
          return;
        }
        const latest = own === this.#sent.length - 1;
        this.#sent.splice(0, own + 1);
        if (latest) this.#asked = null;
      });
    });
  }

  #key = (at: Address<F>) => JSON.stringify(at);

  /** `next`, with each value equal to the one in `before` taken from `before` */
  #kept(before: Address<F> | null, next: Address<F>): Address<F> {
    if (!before) return next;
    const was = before as Record<string, unknown>;
    const now = next as Record<string, unknown>;
    const fields: Fields = this.#fields;
    const kept = Object.fromEntries(
      Object.keys(now).map((key) => {
        const field = fields[key];
        const same = field
          ? field.write(was[key]) === field.write(now[key])
          : was[key] === now[key];
        return [key, same ? was[key] : now[key]];
      })
    );
    return Object.keys(kept).every((key) => kept[key] === was[key]) ? before : (kept as Address<F>);
  }

  /** Shows the address with `next` in place of what it holds of those values */
  set(next: Partial<Address<F>>) {
    const query = writeAddress(this.#query(), this.#fields, { ...this.at, ...next });
    const at = readAddress(query, this.#fields);
    const key = this.#key(at);
    if (!this.#sent.length && key === this.#key(readAddress(this.#query(), this.#fields))) return;
    this.#asked = at;
    this.#sent.push(key);
    this.#show(query);
  }

  /** A filter changed: the list starts again from its first page */
  filter(next: Partial<Address<F>>) {
    this.set({ ...next, page: 1 });
  }
}
