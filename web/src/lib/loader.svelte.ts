import type { Outcome } from "./request";

/**
 * Data a region shows, from `fetch`. One load runs at a time: asking while one runs loads once
 * more after it, and each answer is taken as it comes, since it is newer than what is shown. A
 * failed load keeps the last data and sets `error`, so what was shown stays on screen. `kept` is
 * handed each answer as it becomes `data`, for rows patched in place rather than replaced.
 *
 * One made with `Loader.keyed` starts from the last answer any loader with its key took, so a
 * screen come back to shows what it showed before while it loads again
 */
export class Loader<T> {
  data = $state.raw<T | undefined>();
  error = $state("");
  /** until the first load is done */
  loading = $state(true);
  #fetch: () => Promise<Outcome<T>>;
  #kept: ((data: T) => void) | undefined;
  #running: Promise<void> | null = null;
  #again = false;
  /** counts the times the data was forgotten, so a load from before leaves it so */
  #cleared = 0;
  #key: string | undefined;
  /** the last answer taken under each key, until the session ends */
  static #held = new Map<string, unknown>();

  constructor(fetch: () => Promise<Outcome<T>>, kept?: (data: T) => void, key?: string) {
    this.#fetch = fetch;
    this.#kept = kept;
    this.#key = key;
    if (key === undefined || !Loader.#held.has(key)) return;
    // a key names one read, so what is held under it is that read's answer
    const held = Loader.#held.get(key) as T;
    kept?.(held);
    this.data = held;
    this.loading = false;
  }

  /** A loader of the read `key` names, which starts from the last answer taken under it */
  static keyed<T>(key: string, fetch: () => Promise<Outcome<T>>, kept?: (data: T) => void) {
    return new Loader(fetch, kept, key);
  }

  /** Forgets every answer held under a key, as the session ends */
  static forget() {
    Loader.#held.clear();
  }

  /** Resolves once the data is current, after the load asked for while one ran too */
  load = (): Promise<void> => {
    if (this.#running) {
      this.#again = true;
      return this.#running;
    }
    this.#running = this.#run().finally(() => (this.#running = null));
    return this.#running;
  };

  /** Forgets the data, back to before the first load; a load on its way is not taken */
  clear() {
    this.#cleared += 1;
    this.data = undefined;
    this.error = "";
    this.loading = true;
  }

  async #run() {
    do {
      this.#again = false;
      const cleared = this.#cleared;
      const outcome = await this.#fetch();
      if (cleared !== this.#cleared) continue;
      if (outcome.ok) {
        this.#kept?.(outcome.data);
        this.data = outcome.data;
        if (this.#key !== undefined) Loader.#held.set(this.#key, outcome.data);
        this.error = "";
      } else {
        this.error = outcome.error;
      }
      this.loading = false;
    } while (this.#again);
  }
}
