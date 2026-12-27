import { SvelteMap, SvelteSet } from "svelte/reactivity";

import { api, byUser, type Schemas } from "#lib/api/client.js";
import type { paths } from "#lib/api/schema.js";
import { patch } from "#lib/lists/keyed.svelte.js";
import { live } from "#lib/live/live.svelte.js";
import { call, type Outcome } from "#lib/request.js";

export type UserSummary = Schemas["UserSummary"];

/** Which users of the directory to read and in what order; the pages are the reader's */
type DirectoryQuery = Omit<
  NonNullable<paths["/api/v0/users"]["get"]["parameters"]["query"]>,
  "offset" | "limit"
>;

/** How long a fetched summary is used before it is fetched again */
export const SUMMARY_TTL_MS = 60_000;

type Entry = { summary: UserSummary; at: number };

/** When a read is wanted: `now` is the time it is asked at, `fresh` skips what is held */
type Reading = { now?: number; fresh?: boolean };

/**
 * What the directory says about users, by username, for the username menu and hover card:
 * fetched on first need from stored data only (never a Soulseek round trip), kept a minute, and
 * patched by `users.updated` frames while a screen follows the `users` topic. Every read and
 * every frame takes a number in turn, and a summary is taken only over one with a lower number,
 * so an answer read before a frame or before a later read does not undo it
 */
class Users {
  #entries = new SvelteMap<string, Entry>();
  #loading = new Map<string, Promise<void>>();
  /** the users nothing is held for whose first summary is on its way. `load` never reads it, so
   * an effect that loads does not run again when it changes */
  #arriving = new SvelteSet<string>();
  /** the last number taken by a read or a frame */
  #turn = 0;
  /** the number of what each user's summary was last taken from */
  #taken = new Map<string, number>();
  /** the last number taken before everything was forgotten */
  #cleared = 0;
  /** our buddies' names, read by `loadBuddies` and kept by every summary that comes in */
  readonly buddies = new SvelteSet<string>();
  /** the names we block, read by `loadBlocked` and kept the same way */
  readonly blocked = new SvelteSet<string>();
  #rosters = {
    buddies: this.#roster(
      this.buddies,
      { buddy: true, sort: "username", order: "asc" },
      (s) => !!s.buddy
    ),
    blocked: this.#roster(this.blocked, { blocked: true }, (s) => !!s.block)
  };

  constructor() {
    live.on("users.updated", (summary) => this.#put(summary, ++this.#turn));
    live.on("users.removed", ({ username }) => {
      this.#taken.set(username, ++this.#turn);
      this.#entries.delete(username);
      for (const roster of Object.values(this.#rosters)) roster.names.delete(username);
    });
  }

  /** The summary held for `username`, whatever its age */
  get(username: string): UserSummary | undefined {
    return this.#entries.get(username)?.summary;
  }

  /** Whether nothing is held for `username` yet and their first summary is on its way */
  arriving(username: string): boolean {
    return this.#arriving.has(username);
  }

  /**
   * Fetches the summary unless one younger than a minute is held, or `fresh` asks for it anyway.
   * A fetch already on its way is joined, except by a fresh one, which wants what is true from
   * the time it was asked for
   */
  load(username: string, { now = Date.now(), fresh = false }: Reading = {}): Promise<void> {
    const entry = this.#entries.get(username);
    if (!fresh && entry && now - entry.at < SUMMARY_TTL_MS) return Promise.resolve();
    const running = this.#loading.get(username);
    if (running && !fresh) return running;
    const turn = ++this.#turn;
    const loading = call(() =>
      api.GET("/api/v0/users/{username}/summary", { params: byUser(username) })
    )
      .then((outcome) => {
        // a summary that can't be fetched leaves the card with what it had; the link still works
        if (outcome.ok) this.#put(outcome.data, turn);
      })
      .finally(() => {
        if (this.#loading.get(username) !== loading) return;
        this.#loading.delete(username);
        this.#arriving.delete(username);
      });
    this.#loading.set(username, loading);
    if (!entry) this.#arriving.add(username);
    return loading;
  }

  /**
   * Shows a write to `username` before the daemon answers it: `fields` go onto the summary held,
   * if one is. Gives back what puts the old values back, for a write that failed, unless a frame
   * or a read has said something newer since
   */
  expect(username: string, fields: Pick<Partial<UserSummary>, "buddy" | "block">): () => void {
    const entry = this.#entries.get(username);
    if (!entry) return () => {};
    const was = $state.snapshot(entry.summary);
    const turn = ++this.#turn;
    this.#put({ ...was, ...fields }, turn);
    return () => {
      if (this.#taken.get(username) === turn) this.#put(was, ++this.#turn);
    };
  }

  /** Every user the directory lists for `query`, read a page at a time; each summary is kept */
  every = async (query: DirectoryQuery): Promise<Outcome<UserSummary[]>> => {
    const found: UserSummary[] = [];
    for (let offset = 0; ;) {
      const turn = ++this.#turn;
      const outcome = await call(() =>
        api.GET("/api/v0/users", { params: { query: { ...query, offset, limit: 500 } } })
      );
      if (!outcome.ok) return outcome;
      for (const summary of outcome.data.items) this.#put(summary, turn);
      found.push(...outcome.data.items);
      offset += outcome.data.items.length;
      if (!outcome.data.items.length || offset >= outcome.data.total) {
        return { ok: true, data: found };
      }
    }
  };

  /**
   * Reads the buddy list into `buddies` unless it was read less than a minute ago, or `fresh`
   * asks for it anyway, as after frames were missed
   */
  loadBuddies(when: Reading = {}): Promise<void> {
    return this.#rosters.buddies.load(when);
  }

  /** Reads who we block into `blocked`, as `loadBuddies` reads the buddies */
  loadBlocked(when: Reading = {}): Promise<void> {
    return this.#rosters.blocked.load(when);
  }

  /**
   * The users `query` lists, as `names`: read whole at most once a minute, and kept in between by
   * every summary that comes in, which `has` says belongs or not
   */
  #roster(names: SvelteSet<string>, query: DirectoryQuery, has: (summary: UserSummary) => boolean) {
    let at = -Infinity;
    let loading: Promise<void> | null = null;
    const load = ({ now = Date.now(), fresh = false }: Reading): Promise<void> => {
      if (!fresh) {
        if (now - at < SUMMARY_TTL_MS) return Promise.resolve();
        if (loading) return loading;
      }
      const began = this.#turn;
      // a list read by name misses no user changed between its pages
      const reading = this.every(query)
        .then((outcome) => {
          // a list that can't be read leaves the names as they were, to be read on the next call
          if (!outcome.ok || began < this.#cleared) return;
          const found = new Set(outcome.data.map((u) => u.username));
          // a name taken after the read began comes from a frame or a read newer than the list
          for (const name of names) {
            if (!found.has(name) && (this.#taken.get(name) ?? 0) <= began) names.delete(name);
          }
          at = now;
        })
        .finally(() => {
          if (loading === reading) loading = null;
        });
      loading = reading;
      return reading;
    };
    const forget = () => {
      names.clear();
      at = -Infinity;
      loading = null;
    };
    return { names, has, load, forget };
  }

  clear() {
    this.#entries.clear();
    for (const roster of Object.values(this.#rosters)) roster.forget();
    this.#loading.clear();
    this.#arriving.clear();
    this.#taken.clear();
    this.#cleared = this.#turn;
  }

  /** Takes `summary`, read or told with number `turn`, unless something newer was taken */
  #put(summary: UserSummary, turn: number) {
    if (turn <= this.#cleared || turn < (this.#taken.get(summary.username) ?? 0)) return;
    this.#taken.set(summary.username, turn);
    for (const roster of Object.values(this.#rosters)) {
      if (roster.has(summary)) roster.names.add(summary.username);
      else roster.names.delete(summary.username);
    }
    const entry = this.#entries.get(summary.username);
    if (entry) {
      patch(entry.summary, summary);
      entry.at = Date.now();
    } else {
      const fresh = $state({ summary, at: Date.now() });
      this.#entries.set(summary.username, fresh);
    }
  }
}

export const users = new Users();
