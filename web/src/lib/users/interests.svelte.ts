import type { Schemas } from "#lib/api/client.js";
import type { Editability } from "#lib/config/editability.js";
import type { ConfigView } from "#lib/config/fields.js";
import type { OptionKey } from "#lib/config/keys.js";
import { fieldOf } from "#lib/config/sections.js";
import { valueAt } from "#lib/config/values.js";
import { editabilityOf, pageWriter, type Views } from "#lib/config/write.js";
import { toast } from "#lib/feedback/toast.svelte.js";

import { ownProfile } from "./profile.svelte";

export type Interests = Schemas["Interests"];

/** What the interests editor's card says about the lists */
export const INTERESTS_HINT = "Used to suggest similar users";

/** Which of the two lists */
export type Side = keyof Interests;

/** The options that hold the lists */
const KEYS: Record<Side, OptionKey> = {
  liked: "soulseek.interests.liked",
  hated: "soulseek.interests.hated"
};

/** What the list on `side` is called */
export const sideLabel = (side: Side) => fieldOf(KEYS[side]).label;

/** How the lists, which are written together, can be changed from a page */
export const interestsEditability = (view: ConfigView): Editability =>
  editabilityOf(view, Object.values(KEYS));

/** The lists the options of `view` hold */
const listsOf = (view: ConfigView): Interests => ({
  liked: valueAt(view.values, KEYS.liked) as string[],
  hated: valueAt(view.values, KEYS.hated) as string[]
});

const otherSide = (side: Side): Side => (side === "liked" ? "hated" : "liked");

const without = (list: string[], interest: string) => list.filter((i) => i !== interest);

/** A change of the lists */
type Edit = (lists: Interests) => Interests;

/**
 * What we like and dislike. A change shows at once and is saved as it is made, one at a time in
 * the order they were made. Each is made to the lists `views` holds when its turn comes, so what
 * was changed elsewhere before it stays. One that could not be saved is taken back
 */
export class OwnInterests {
  #views: Views;
  #write: ReturnType<typeof pageWriter>;
  /** the changes not yet answered, oldest first */
  #waiting = $state.raw<Edit[]>([]);
  #settled: Promise<void> = Promise.resolve();

  constructor(views: Views) {
    this.#views = views;
    this.#write = pageWriter(views);
    ownProfile.need();
  }

  /** The lists as the daemon holds them: our profile's for a role that may not read the options */
  get #held(): Interests | undefined {
    return this.#views.data ? listsOf(this.#views.data) : ownProfile.data?.interests;
  }

  /** Whether the lists are known, which they are not until they are read */
  get known(): boolean {
    return this.#held !== undefined;
  }

  get lists(): Interests {
    return this.#waiting.reduce(
      (lists, edit) => edit(lists),
      this.#held ?? { liked: [], hated: [] }
    );
  }

  /** Resolves once every change made so far has been answered */
  get settled(): Promise<void> {
    return this.#settled;
  }

  add = (side: Side, text: string) => {
    // in the form the server is told, so an interest moved from the other list leaves it
    const interest = text.trim().toLowerCase();
    if (!interest || this.lists[side].includes(interest)) return;
    const other = otherSide(side);
    // the list it leaves goes first, since it can only be on one, also when each has its own file
    this.#save([other, side], (lists) => ({
      ...lists,
      [side]: [...without(lists[side], interest), interest],
      [other]: without(lists[other], interest)
    }));
  };

  remove = (side: Side, interest: string) =>
    this.#save([side, otherSide(side)], (lists) => ({
      ...lists,
      [side]: without(lists[side], interest)
    }));

  /** Saves both lists with `edit` made, written in the order of `sides` */
  #save(sides: Side[], edit: Edit) {
    this.#waiting = [...this.#waiting, edit];
    this.#settled = this.#write((view) => {
      const lists = edit(listsOf(view));
      return Object.fromEntries(sides.map((side) => [KEYS[side], lists[side]]));
    }).then((outcome) => {
      this.#waiting = this.#waiting.filter((waiting) => waiting !== edit);
      if (!outcome.ok) toast(outcome.error, "error");
    });
  }
}
