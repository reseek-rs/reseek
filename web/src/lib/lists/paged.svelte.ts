import { untrack } from "svelte";

import { keepCurrent } from "#lib/live/keep.svelte.js";
import type { Topic } from "#lib/live/live.svelte.js";
import type { Outcome } from "#lib/request.js";

import { Keyed, same } from "./keyed.svelte";
import { pageCount, type Place } from "./pages";

/** One page of a list the daemon pages, and how many rows the whole list holds */
export type Page<T> = { items: T[]; total: number };

type Spec<T, Q> = {
  key: (row: T) => string;
  /** what the daemon filters and sorts the list by; a change reads the page again */
  query: () => Q;
  /** the place the address holds */
  place: () => Place;
  /** writes a place into the address, which `place` then gives back */
  onplace: (place: Place) => void;
  read: (query: Q, at: { offset: number; limit: number }) => Promise<Outcome<Page<T>>>;
  /** the topic of the event stream that keeps the list current */
  topic?: () => Topic | undefined;
};

/**
 * A list the daemon pages, one page of it held at a time: the place comes from the address, and
 * a change of it or of the query reads that page. Rows are patched in place by their key, and an
 * answer a later read overtook is not taken. A page past the end, as after a removal or a
 * filter, moves to the last one. Make it while the component is being set up
 */
export class Paged<T extends object, Q> {
  readonly rows: Keyed<T>;
  /** how many rows the whole list holds */
  total = $state(0);
  /** until the first read is answered */
  loaded = $state(false);
  error = $state("");
  /**
   * whether the rows and the error held answer the query asked now: false from a change of the
   * query until its answer comes, while they still answer the one before
   */
  readonly current: boolean;
  /** reads the page shown again, once the list is no longer held */
  readonly reload: () => void;
  #spec: Spec<T, Q>;
  /** the keys of the page shown, in the daemon's order */
  #order = $state.raw<string[]>([]);
  /** a place this list moved to that the address has not given back yet */
  #asked = $state.raw<Place | null>(null);
  /** the query of the answer held, as `#query` writes it */
  #answers = $state<string | null>(null);

  readonly page: number;
  readonly size: number;
  /** the page shown, in the daemon's order */
  readonly items: T[];
  #query: string;

  constructor(spec: Spec<T, Q>) {
    this.#spec = spec;
    this.rows = new Keyed(spec.key);
    // apart, so an address given back with the same values reads nothing again
    this.page = $derived((this.#asked ?? spec.place()).page);
    this.size = $derived((this.#asked ?? spec.place()).size);
    this.items = $derived(this.#order.flatMap((key) => this.rows.get(key) ?? []));
    // as text, so a query built again with the same values reads nothing again
    this.#query = $derived(JSON.stringify(spec.query()));
    this.current = $derived(this.#answers === this.#query);
    // the address moved, by this list or by a link: it is the place again
    $effect.pre(() => {
      spec.place();
      untrack(() => (this.#asked = null));
    });
    $effect(() => {
      void this.#query;
      void this.page;
      void this.size;
      untrack(() => void this.load());
    });
    this.reload = keepCurrent(() => void this.load(), spec.topic, this.rows.freeze);
  }

  /** Reads the page shown */
  load = async () => {
    const turn = this.rows.reading();
    const { page, size } = this;
    const offset = (page - 1) * size;
    const query = this.#spec.query();
    const outcome = await this.#spec.read(query, { offset, limit: size });
    if (!outcome.ok) {
      if (!this.rows.abandon(turn)) return;
      this.#answers = JSON.stringify(query);
      this.error = outcome.error;
      this.loaded = true;
      return;
    }
    if (!this.rows.latest(turn)) return;
    const { items, total } = outcome.data;
    if (page > 1 && offset >= total) {
      this.rows.abandon(turn);
      this.go({ page: pageCount(total, size), size });
      return;
    }
    this.rows.reconcile(items, turn);
    const order = items.map(this.#spec.key);
    if (!same(order, this.#order)) this.#order = order;
    this.#answers = JSON.stringify(query);
    this.total = total;
    this.error = "";
    this.loaded = true;
  };

  /** Shows another place at once, and writes it into the address */
  go(place: Place) {
    this.#asked = place;
    this.#spec.onplace(place);
  }
}
