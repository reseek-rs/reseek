import { api } from "#lib/api/client.js";
import { listText } from "#lib/format.js";
import { same } from "#lib/lists/keyed.svelte.js";
import { call, type Outcome } from "#lib/request.js";

import { clearing, type Editability, editability, fileOf } from "./editability";
import type { ConfigView } from "./fields";
import { sections } from "./sections";
import { valueAt } from "./values";

/**
 * Writes `set` and `unset` into the configuration file `file`, at the file's revision the view
 * read and at `revision` of the options: the view's, or the one the write before this one left
 */
export const patchFile = (
  view: ConfigView,
  file: string,
  set: Record<string, unknown>,
  unset: string[],
  revision: string = view.revision
) =>
  call(() =>
    api.PATCH("/api/v0/options/file", {
      body: {
        file,
        revision: view.files.find((f) => f.name === file)?.revision ?? null,
        optionsRevision: revision,
        set,
        unset
      }
    })
  );

/** Replaces the text of the configuration file `file`, read at `revision` */
export const replaceFile = (file: string, text: string, revision: string | null) =>
  call(() => api.PUT("/api/v0/options/file", { body: { text, revision, file } }));

/**
 * Sets and removes runtime overrides lasting `expiresIn`, made against `revision` of the options
 */
export const patchOverrides = (
  revision: string,
  set: Record<string, unknown>,
  unset: string[],
  expiresIn: string | null
) =>
  call(() =>
    api.PATCH("/api/v0/options", {
      body: { expiresIn, set, unset, revision }
    })
  );

/** What a save to the files did, as far as it got */
type Saved = {
  outcome: Outcome<null>;
  /** the keys saved, whose value in the file is the one in effect or waits for a restart */
  saved: string[];
  /** the keys of the write that was refused, none when every write went through */
  refused: string[];
  /** the keys whose new value waits for a restart */
  restart: string[];
};

/**
 * Saves `set` and `unset` to the files that hold each key, from the options `view` holds. Files
 * are written one after another in the order of their first key in `set`, then `unset`, each at
 * the revision the one before it left, up to the first refused. A runtime override of a key saved
 * ends with the save, so the value saved is the one in effect
 */
export const saveToFiles = async (
  view: ConfigView,
  set: Record<string, unknown>,
  unset: string[]
): Promise<Saved> => {
  const keys = [...Object.keys(set), ...unset];
  const overridden = keys.filter((key) => key in view.overrides);
  const saved: string[] = [];
  const restart: string[] = [];
  let revision = view.revision;
  for (const [file, inFile] of Map.groupBy(keys, (key) => fileOf(view, key))) {
    const outcome = await patchFile(
      view,
      file,
      Object.fromEntries(inFile.filter((k) => k in set).map((k) => [k, set[k]])),
      inFile.filter((k) => unset.includes(k)),
      revision
    );
    if (!outcome.ok) return { outcome, saved, refused: inFile, restart };
    // an overridden key is saved once its override is gone too
    saved.push(...inFile.filter((key) => !overridden.includes(key)));
    restart.push(...outcome.data.restartRequired);
    revision = outcome.data.optionsRevision;
  }
  // a save drops an override only when it changes the file's value, not when it writes the same
  if (overridden.length) {
    const outcome = await patchOverrides(revision, {}, overridden, null);
    if (!outcome.ok) return { outcome, saved, refused: overridden, restart };
    saved.push(...overridden);
  }
  return { outcome: { ok: true, data: null }, saved, refused: [], restart };
};

/** Removes the runtime override of `key`, made against the revision of the options the view read */
export const removeOverride = (view: ConfigView, key: string) =>
  call(() =>
    api.DELETE("/api/v0/options/overrides/{key}", {
      params: { path: { key }, query: { revision: view.revision } }
    })
  );

/** Why nothing can be changed from a page before its options are read */
export const SETTINGS_LOADING = "Settings are still loading";

/** A write that failed */
export type Refused = Extract<Outcome<unknown>, { ok: false }>;

/**
 * Whether a write failed because what it was made against changed since the view was read: the
 * options, or the file it writes, as another admin's save or an edit on disk changes them
 */
export const changedUnder = (failure: Refused): boolean =>
  failure.status === 409 &&
  (failure.error.startsWith("The options changed since they were read") ||
    failure.error.startsWith("The configuration file changed on disk"));

/**
 * What `key` is called: its settings label, with the heading it is under when another option of
 * its section has the same label, or the key for an option without a field
 */
const nameOf = (key: string) => {
  const fields = sections.find((s) => s.fields.some((f) => f.key === key))?.fields ?? [];
  const field = fields.find((f) => f.key === key);
  if (!field) return key;
  const shared = fields.some((f) => f !== field && f.label === field.label);
  return shared && field.heading ? `${field.label} (${field.heading})` : field.label;
};

/** The options of the view `after` whose values differ from those in `before` */
export const changedBetween = (before: unknown, after: ConfigView): string[] =>
  Object.keys(after.fields).filter(
    (key) => !same(valueAt(before, key), valueAt(after.values, key))
  );

/**
 * What a write `changedUnder` refused says: the options that changed, when known, and that the
 * edits wait
 */
export const changedText = (keys: string[]) => {
  const names = [...new Set(keys.map(nameOf))];
  return names.length
    ? `${listText(names)} changed meanwhile. Check your changes and save again.`
    : "The settings changed meanwhile. Check your changes and save again.";
};

/** The options view as a page holds it, read again on demand */
export type Views = { data: ConfigView | undefined; load: () => Promise<void> };

/**
 * The failure of a write `changedUnder` refused, once `views` holds the options as they are now,
 * saying what changed since `before`
 */
export const refusedUnder = async (
  views: Views,
  before: ConfigView,
  failure: Refused
): Promise<Refused> => {
  await views.load();
  return {
    ...failure,
    error: changedText(views.data ? changedBetween(before.values, views.data) : [])
  };
};

/**
 * How a page outside Settings changes `keys` together: locked when any of them is, applied until
 * removed when any of them can't be saved to its file, else saved
 */
export const editabilityOf = (view: ConfigView, keys: string[]): Editability => {
  const each = keys.map((key) => editability(view, key, "page"));
  return (
    each.find((e) => e.mode === "locked") ??
    each.find((e) => e.mode === "runtime") ?? { mode: "save", notice: null }
  );
};

/**
 * Writes a change made on a page outside Settings, from the options `views` holds, as
 * `editabilityOf` says: to each key's file as `saveToFiles` does, so what must already hold should
 * a later write fail goes first, or as runtime overrides that last until removed. Ends once
 * `views` holds the options the write left, so the page's next change is made from them; one
 * refused because the options changed since says what changed
 */
export const writeFromPage = async (
  views: Views,
  set: Record<string, unknown>,
  unset: string[] = []
): Promise<Outcome<null>> => {
  const view = views.data;
  if (!view) return { ok: false, error: SETTINGS_LOADING, status: 0 };
  const outcome = await written(view, set, unset);
  if (!outcome.ok && changedUnder(outcome)) return refusedUnder(views, view, outcome);
  if (outcome.ok) await views.load();
  return outcome;
};

/** The last write asked for on each page's options, done or not */
const lastWrites = new WeakMap<Views, Promise<unknown>>();

/**
 * Runs `write` once the writes asked for before it on `views` are done, so everything a page
 * changes is made from the options the change before it left. One that changes options without
 * `writeFromPage`, such as an upload, reads `views` again before it ends
 */
export const inTurn = <T>(views: Views, write: () => Promise<T>): Promise<T> => {
  const run = (lastWrites.get(views) ?? Promise.resolve()).then(write);
  // a write that threw still lets the next one go; its own caller gets the rejection
  lastWrites.set(
    views,
    run.catch(() => undefined)
  );
  return run;
};

/**
 * Writes from a page that saves each change as it is made, `inTurn`: `change` gives what to set
 * from the options as the write before it left them
 */
export const pageWriter =
  (views: Views) =>
  (change: (view: ConfigView) => Record<string, unknown>): Promise<Outcome<null>> =>
    inTurn(views, () => writeFromPage(views, views.data ? change(views.data) : {}));

/** `set` and `unset` written from `view` as `writeFromPage` says */
const written = async (
  view: ConfigView,
  set: Record<string, unknown>,
  unset: string[]
): Promise<Outcome<null>> => {
  const keys = [...Object.keys(set), ...unset];
  const edit = editabilityOf(view, keys);
  if (edit.mode === "locked")
    return { ok: false, error: edit.notice ?? "Remote configuration is off", status: 0 };
  if (edit.mode === "runtime") {
    // an unset here would drop no more than a runtime override, leaving the file's value
    for (const key of unset) {
      const held = clearing(view, key, "runtime");
      if (held) return { ok: false, error: `${key}: ${held}`, status: 0 };
    }
    const outcome = await patchOverrides(view.revision, set, unset, null);
    return outcome.ok ? { ok: true, data: null } : outcome;
  }
  return (await saveToFiles(view, set, unset)).outcome;
};
