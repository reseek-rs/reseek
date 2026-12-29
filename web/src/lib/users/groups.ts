import type { Schemas } from "#lib/api/client.js";
import { countProblem } from "#lib/config/bounds.js";
import type { OptionKey } from "#lib/config/keys.js";
import {
  columnOf,
  type Described,
  GLOBAL_SETTING,
  LIMIT_MEASURES,
  LIMIT_WINDOWS
} from "#lib/config/sections.js";
import { valueAt as at } from "#lib/config/values.js";
import { capital, listText, plural } from "#lib/format.js";
import { same } from "#lib/lists/keyed.svelte.js";

import type { AnswersChange } from "./answers";

export type GroupSummary = Schemas["GroupSummary"];
export type UserGroup = Schemas["UserGroup"];
type GroupRule = Schemas["GroupRule"];

/** The option that holds the groups by name */
export const GROUPS: OptionKey = "transfers.groups";
/** The option that holds, for each share not everyone sees, the groups that see it */
export const VISIBLE_TO: OptionKey = "shares.visible_to";
/** The option that holds the groups in the order they go */
export const ORDER: OptionKey = "transfers.group_order";
/** The option that holds the groups whose members may send us files */
const SENDERS: OptionKey = "transfers.download.received.from";
/** The group everyone is in, below every other, which holds what no group above sets */
export const DEFAULT = "default";

/** Why `name` can't name a group, null when it can; `taken` are the names in use */
export const nameProblem = (name: string, taken: string[]): string | null => {
  if (!name) return "Give the group a name";
  if (!/^[a-z0-9_-]{1,32}$/.test(name)) return "Use up to 32 of a-z, 0-9, _ and -";
  if (taken.includes(name)) return `There is already a group named ${name}`;
  return null;
};

/** The groups we put a user in by hand */
export const chosenGroups = (groups: UserGroup[]): string[] =>
  groups.filter((g) => g.rules.includes("manual")).map((g) => g.name);

/** Whether a user is in `group` for nothing but `rules`, which what is beside it may already say */
export const onlyBy = (group: UserGroup, ...rules: GroupRule[]) =>
  group.rules.every((rule) => rules.includes(rule));

/** Whether users can be put in `group`: any the configuration has but everyone's */
export const takesMembers = (group: GroupSummary) => group.defined && group.name !== DEFAULT;

/** `names` with `name` in it, once */
export const withGroup = (names: string[], name: string) =>
  names.includes(name) ? names : [...names, name];

/** `names` without `name` */
export const withoutGroup = (names: string[], name: string) => names.filter((n) => n !== name);

/** The groups of the options `values` but everyone's, by name, which an option can list */
export const groupChoices = (values: unknown): string[] =>
  Object.keys(mapOf(values, GROUPS))
    .filter((name) => name !== DEFAULT)
    .toSorted();

/** Each share alias with the groups that see it; a share not listed is seen by everyone */
export type VisibleTo = Record<string, string[]>;

const sameAlias = (a: string, b: string) => a.toLowerCase() === b.toLowerCase();

/** The groups that see the share `alias`, matched ignoring case; null when everyone does */
export const audienceOf = (map: VisibleTo, alias: string): string[] | null =>
  Object.entries(map).find(([listed]) => sameAlias(listed, alias))?.[1] ?? null;

/** `map` with the share `alias` seen by `groups`, or by everyone for null */
export const withAudience = (map: VisibleTo, alias: string, groups: string[] | null): VisibleTo => {
  const others = Object.entries(map).filter(([listed]) => !sameAlias(listed, alias));
  return Object.fromEntries(groups === null ? others : [...others, [alias, groups]]);
};

/**
 * `map` with `group` seeing exactly the shares `aliases` of those not everyone sees. A share
 * everyone saw becomes one only `group` sees; a share left with no group stays listed, so nobody
 * sees it rather than everyone
 */
export const withShares = (map: VisibleTo, group: string, aliases: string[]): VisibleTo => {
  const next: VisibleTo = Object.fromEntries(
    Object.entries(map).map(([listed, groups]) => {
      const rest = groups.filter((g) => g !== group);
      return [listed, aliases.some((a) => sameAlias(a, listed)) ? [...rest, group] : rest];
    })
  );
  for (const alias of aliases) if (audienceOf(next, alias) === null) next[alias] = [group];
  return next;
};

/**
 * `map` with the group `from` called `to` in every share's list, or taken out of them for null. A
 * share left with no group stays listed, so nobody sees it rather than everyone
 */
const renamedIn = (map: VisibleTo, from: string, to: string | null): VisibleTo =>
  Object.fromEntries(
    Object.entries(map).map(([alias, groups]) => [
      alias,
      [...new Set(groups.flatMap((g) => (g !== from ? [g] : to ? [to] : [])))]
    ])
  );

/**
 * The options that list groups by name, each that names the group `from` with it called `to`, or
 * left out for null
 */
const renamedInLists = (
  values: unknown,
  from: string,
  to: string | null
): Record<string, string[]> =>
  Object.fromEntries(
    [ORDER, SENDERS].flatMap((key) => {
      const names = listOf(values, key);
      if (!names.includes(from)) return [];
      return [[key, names.flatMap((g) => (g !== from ? [g] : to ? [to] : []))]];
    })
  );

/** `names` with the one at `from` moved to `to`, the others keeping their order */
export const movedIn = (names: string[], from: number, to: number): string[] => {
  const next = names.filter((_, i) => i !== from);
  next.splice(to, 0, names[from]);
  return next;
};

/** A group's upload settings as the options hold them, nested as `limits.daily.files` */
export type Upload = Record<string, unknown>;

type LimitWindow = Schemas["LimitWindow"];
type LimitMeasure = Schemas["LimitMeasure"];

/** A setting of a group's uploads, by its dotted key inside them */
export type UploadKey =
  | "strategy"
  | "slots"
  | "speed_limit"
  | `limits.${LimitWindow}.${LimitMeasure}`;

/** A count a group can set: its dotted key inside the upload settings, and what `0` means */
export type UploadField = {
  key: Exclude<UploadKey, "strategy">;
  /** what `0` is called in a summary */
  none: string;
  /** a set value in a summary */
  text: (n: number) => string;
  /** the per-user limit it is, for one */
  limit?: { window: LimitWindow; measure: LimitMeasure };
};

const WINDOW_WORDS: Record<LimitWindow, string> = {
  queued: "queued",
  daily: "daily",
  weekly: "weekly"
};
const MEASURE_WORDS: Record<LimitMeasure, [one: string, many: string, unit: string]> = {
  files: ["file", "files", "file"],
  megabytes: ["MB", "MB", "size"],
  failures: ["failure", "failures", "failure"]
};

/** A per-user limit in a few words, "Daily 10 files", or "No daily file limit" for none */
export const limitText = (window: LimitWindow, measure: LimitMeasure, limit: number | null) => {
  const [one, many, unit] = MEASURE_WORDS[measure];
  return limit === null || limit === 0
    ? `No ${WINDOW_WORDS[window]} ${unit} limit`
    : `${capital(WINDOW_WORDS[window])} ${measure === "megabytes" ? `${limit} MB` : plural(limit, one, many)}`;
};

/** The counts a group can set, in the order a form shows them */
export const UPLOAD_COUNTS: UploadField[] = [
  {
    key: "slots",
    none: "Every slot",
    text: (n) => plural(n, "slot", "slots")
  },
  {
    key: "speed_limit",
    none: "No speed limit",
    text: (n) => `${n} KiB/s`
  },
  ...LIMIT_WINDOWS.flatMap((window) =>
    LIMIT_MEASURES.map((measure): UploadField => ({
      key: `limits.${window}.${measure}`,
      none: limitText(window, measure, null),
      text: (n: number) => limitText(window, measure, n),
      limit: { window, measure }
    }))
  )
];

/** The queue orders, by the names the options hold */
export const STRATEGIES: Record<string, string> = {
  roundrobin: "Round robin",
  firstinfirstout: "First in, first out"
};

/** Every setting of a group's uploads, by its dotted key */
export const UPLOAD_KEYS: UploadKey[] = ["strategy", ...UPLOAD_COUNTS.map((f) => f.key)];

/** A bound of the rule for users who share too little */
export type BoundKey = "files" | "directories";

/** Both bounds of that rule, in the order a form shows them */
export const BOUND_KEYS: BoundKey[] = ["files", "directories"];

/** The settings page's field for a bound */
export const boundField = (key: BoundKey): Described =>
  columnOf(GROUPS, `shares_fewer_than.${key}`);

/**
 * The settings page's field for an upload setting of `group`, whose counts for everyone are the
 * global settings when not set
 */
export const uploadField = (group: string, key: UploadKey): Described => {
  const field = columnOf(GROUPS, `upload.${key}`);
  // no option outside the groups holds a queue order
  return group === DEFAULT && key !== "strategy"
    ? { ...field, placeholder: GLOBAL_SETTING }
    : field;
};

/**
 * The draft of a group's upload settings: the text each field's input holds, empty for one not
 * set and `0` for no limit
 */
export const uploadDraft = (upload: Upload | null | undefined): Record<string, string> =>
  Object.fromEntries(
    UPLOAD_KEYS.map((key) => {
      const held = at(upload, key);
      return [key, held === null || held === undefined ? "" : String(held)];
    })
  );

/** The count typed in `text`, null for none, or why `field` can't take it */
export const countIn = (text: string, field: Described): number | null | string => {
  if (!text.trim()) return null;
  const n = Number(text);
  const problem = countProblem(field, n);
  return problem ? `${field.label} ${problem}` : n;
};

/**
 * The upload settings a draft holds, every one of them with null for not set, or what is wrong
 * with the first field that can't be saved
 */
export const uploadOf = (draft: Record<string, string>): { upload: Upload } | { error: string } => {
  const upload: Upload = {
    strategy: draft.strategy || null,
    limits: Object.fromEntries(LIMIT_WINDOWS.map((w) => [w, {}]))
  };
  for (const field of UPLOAD_COUNTS) {
    const n = countIn(draft[field.key] ?? "", columnOf(GROUPS, `upload.${field.key}`));
    if (typeof n === "string") return { error: n };
    if (field.limit)
      (upload.limits as Record<string, Upload>)[field.limit.window][field.limit.measure] = n;
    else upload[field.key] = n;
  }
  return { upload };
};

/** What no per-user limit at all is called */
const NO_LIMITS = "No per-user limits";

/** What a group sets, a phrase each, in the order a form shows them; nothing for none */
export const settingsText = (upload: Upload | null | undefined): string[] => {
  const strategy = at(upload, "strategy");
  const unlimited = UPLOAD_COUNTS.every((field) => !field.limit || at(upload, field.key) === 0);
  return [
    ...(typeof strategy === "string" ? [STRATEGIES[strategy] ?? strategy] : []),
    ...UPLOAD_COUNTS.flatMap((field) => {
      const held = at(upload, field.key);
      if (typeof held !== "number" || (unlimited && field.limit)) return [];
      return [held === 0 ? field.none : field.text(held)];
    }),
    ...(unlimited ? [NO_LIMITS] : [])
  ];
};

/** The names of the settings a group sets, as a person reads them, "daily file limit" */
export const settingNames = (upload: Upload | null | undefined): string[] => {
  const strategy = at(upload, "strategy");
  return [
    ...(typeof strategy === "string" ? ["queue order"] : []),
    ...UPLOAD_COUNTS.flatMap((field) => {
      if ((at(upload, field.key) ?? null) === null) return [];
      if (!field.limit) return [field.key === "slots" ? "slots" : "speed limit"];
      return [`${WINDOW_WORDS[field.limit.window]} ${MEASURE_WORDS[field.limit.measure][2]} limit`];
    })
  ];
};

/** The settings of `names` that `upload` does not set */
export const notSetBy = (names: string[], upload: Upload | null | undefined) => {
  const held = new Set(settingNames(upload));
  return names.filter((name) => !held.has(name));
};

/** The name a group is shown by: the default group is everyone */
export const groupLabel = (name: string) => (name === DEFAULT ? "Everyone" : name);

/** The slots of a user's queue: null is every slot */
const slotsText = (slots: number | null | undefined) =>
  slots ? plural(slots, "slot", "slots") : "every slot";

/** The per-user limits of a user's uploads, each with its group, one phrase when a group lifts all */
const limitsText = (limits: Schemas["GroupLimit"][]): string[] => {
  const [first] = limits;
  const lifted =
    limits.length === LIMIT_WINDOWS.length * LIMIT_MEASURES.length &&
    limits.every((l) => !l.limit && l.group === first.group);
  if (lifted) return [`${NO_LIMITS} (${groupLabel(first.group)})`];
  return limits.map(
    (l) => `${limitText(l.window, l.measure, l.limit ?? null)} (${groupLabel(l.group)})`
  );
};

/**
 * What a user's uploads get and which group each comes from, "Queue: friends · Speed: no limit
 * (friends) · Daily 10 files (slow)"; a group that sets nothing is not named
 */
export const uploadsText = (uploads: Schemas["UserUploads"]): string =>
  [
    `Queue: ${groupLabel(uploads.queue)} (${slotsText(uploads.slots)})`,
    `Speed: ${uploads.speedLimit ? `${uploads.speedLimit} KiB/s` : "no limit"} (${groupLabel(uploads.speed)})`,
    ...limitsText(uploads.limits)
  ].join(" · ");

/** The group whose queue a user waits in, with its color, null for everyone's */
export const queueOf = (user: { groups: UserGroup[]; uploads: Schemas["UserUploads"] }) =>
  user.groups.find((g) => g.name === user.uploads.queue) ?? null;

/** Whether a buddy needs a badge of its own: one in a queue for buddies is said by the queue's badge */
export const buddyBadge = (user: {
  buddy?: Schemas["Buddy"] | null;
  groups: UserGroup[];
  uploads: Schemas["UserUploads"];
}) => {
  const queue = queueOf(user);
  return !!user.buddy && !(queue && onlyBy(queue, "buddies"));
};

/** What the group editor holds when it saves */
export type GroupForm = {
  /** the group's name as the form opened, empty for a new group */
  from: string;
  name: string;
  color: string;
  /** the codes of the countries whose users are in it */
  countries: string[];
  /** what changes in what its members are told */
  answers: AnswersChange["changed"];
  /** the upload settings as drafted */
  draft: Record<string, string>;
  /** the share aliases the group sees, null for everyone's group, which none is shown to */
  seen: string[] | null;
  /** what users share fewer than to be in it, as typed, for a group with that rule */
  bounds?: Record<BoundKey, string>;
};

/** An options write: what is set and what is taken out */
export type OptionsPatch = { set: Record<string, unknown>; unset: string[] };

/** The shares that `after` shows to no one and `before` did not */
const hiddenBy = (before: VisibleTo, after: VisibleTo) =>
  Object.entries(after).flatMap(([alias, groups]) =>
    groups.length === 0 && audienceOf(before, alias)?.length !== 0 ? [alias] : []
  );

const listOf = (values: unknown, key: string) => (at(values, key) ?? []) as string[];
const mapOf = <T>(values: unknown, key: string) => (at(values, key) ?? {}) as Record<string, T>;

/**
 * The options a group editor's save writes over `values`, the options as they run, with the
 * shares it leaves seen by no one; or what is wrong with the form. A group is one whole entry of
 * the groups, null for a setting not set. A rename follows into every option that names
 * the group
 */
export const groupPatch = (
  values: unknown,
  form: GroupForm
): (OptionsPatch & { hidden: string[] }) | { error: string } => {
  const parsed = uploadOf(form.draft);
  if ("error" in parsed) return parsed;
  const bounds: Partial<Record<BoundKey, number | null>> = {};
  if (form.bounds) {
    for (const key of BOUND_KEYS) {
      const n = countIn(form.bounds[key], boundField(key));
      if (typeof n === "string") return { error: n };
      bounds[key] = n;
    }
  }
  const groups = mapOf<{ answers?: object }>(values, GROUPS);
  const held = groups[form.from];
  // everyone's group takes only upload settings
  const own =
    form.from === DEFAULT
      ? {}
      : {
          color: form.color,
          countries: form.countries,
          answers: { ...held?.answers, ...form.answers },
          ...(form.bounds ? { shares_fewer_than: bounds } : {})
        };
  const set: Record<string, unknown> = {
    [GROUPS]: {
      ...Object.fromEntries(Object.entries(groups).filter(([n]) => n !== form.from)),
      [form.name]: { ...held, ...own, upload: parsed.upload }
    }
  };
  const renamed = !!form.from && form.name !== form.from;
  if (renamed) Object.assign(set, renamedInLists(values, form.from, form.name));
  const before = mapOf<string[]>(values, VISIBLE_TO);
  let after = before;
  if (form.seen) {
    after = withShares(
      renamed ? renamedIn(before, form.from, form.name) : before,
      form.name,
      form.seen
    );
    if (!same(after, before)) set[VISIBLE_TO] = after;
  }
  return { set, unset: [], hidden: hiddenBy(before, after) };
};

/**
 * The options that delete the group `name` over `values`: out of the groups and every option
 * that names it, with the shares that leaves seen by no one
 */
export const deletePatch = (values: unknown, name: string): OptionsPatch & { hidden: string[] } => {
  const groups = mapOf<unknown>(values, GROUPS);
  const set: Record<string, unknown> = {
    [GROUPS]: Object.fromEntries(Object.entries(groups).filter(([n]) => n !== name)),
    ...renamedInLists(values, name, null)
  };
  const before = mapOf<string[]>(values, VISIBLE_TO);
  const after = renamedIn(before, name, null);
  if (!same(after, before)) set[VISIBLE_TO] = after;
  return { set, unset: [], hidden: hiddenBy(before, after) };
};

/** `done`, then which shares are now seen by no one, when any are */
export const withHidden = (done: string, hidden: string[]) =>
  hidden.length
    ? `${done} · ${listText(hidden)} ${hidden.length === 1 ? "is" : "are"} now seen by no one`
    : done;
