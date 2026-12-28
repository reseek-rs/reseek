import { api, byUser, type Schemas } from "#lib/api/client.js";
import { same } from "#lib/lists/keyed.svelte.js";
import { Loader } from "#lib/loader.svelte.js";
import { call } from "#lib/request.js";

import { BLACKLISTED, type GroupSummary } from "./groups";

/** Who the profile is previewed for: a user, or one made up who is in exactly `groups` */
export type Asked = { username: string } | { groups: string[] };

/** A group the preview can be asked for */
export type GroupChoice = Pick<GroupSummary, "name" | "color">;

/** The groups a preview can be asked for. A block goes before every group */
export const previewChoices = (groups: GroupSummary[]): GroupChoice[] => [
  { name: BLACKLISTED },
  ...groups
];

const read = (asked: Asked) =>
  "groups" in asked
    ? call(() => api.GET("/api/v0/profile/preview", { params: { query: { group: asked.groups } } }))
    : call(() => api.GET("/api/v0/profile/preview/{username}", { params: byUser(asked.username) }));

/**
 * Our profile as whoever `asked` names is sent it, null while no one is named. An answer is kept
 * with who it was for, so one that lands after the choice moved on is known to be of another
 */
export class Preview {
  #asked: () => Asked | null;
  /** who the load under way is for */
  #loading: Asked | null = null;
  /** who the last load that failed was for */
  #failed = $state.raw<Asked | null>(null);
  #loader = new Loader<{ asked: Asked; profile: Schemas["ProfilePreview"] }>(async () => {
    // set by `load`, the only caller
    const asked = this.#loading!;
    const outcome = await read(asked);
    if (outcome.ok) return { ok: true, data: { asked, profile: outcome.data } };
    this.#failed = asked;
    return outcome;
  });

  constructor(asked: () => Asked | null) {
    this.#asked = asked;
  }

  /** what is held is not of who is asked for now */
  readonly stale = $derived.by(() => !same(this.#loader.data?.asked, this.#asked()));
  /** why the last load for who is asked for now failed, empty when it did not */
  readonly error = $derived.by(() => (same(this.#failed, this.#asked()) ? this.#loader.error : ""));
  /** the last answer, null when who is asked for now can't be loaded and it is of another */
  readonly shown = $derived.by(() =>
    this.stale && this.error ? null : (this.#loader.data ?? null)
  );

  load = async () => {
    const asked = this.#asked();
    if (!asked) return;
    this.#loading = asked;
    await this.#loader.load();
  };
}
