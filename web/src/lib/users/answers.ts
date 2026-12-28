import type { Schemas } from "#lib/api/client.js";
import type { OptionKey } from "#lib/config/keys.js";
import { valueAt } from "#lib/config/values.js";

import { BLACKLISTED, BUDDIES, countIn, LEECHERS } from "./groups";

/** What a group sets of what its members are told, as the options hold it */
export type Answers = Record<string, unknown>;

/** A setting of what a group's members are told, by its key inside the group's answers */
export type AnswerKey =
  | "description"
  | "picture"
  | "upload_slots"
  | "queue_length"
  | "free_slot"
  | "upload_speed"
  | "queue_place"
  | "refusal_reason";

/**
 * What a setting is told as: not set, so another group's or everyone's; none, which is no text,
 * no picture or the built-in message; the real figure; a yes or a no; or a value of the group's own
 */
export type Choice = "unset" | "none" | "real" | "yes" | "no" | "own";

/** A setting as the form holds it: the choice, and what is typed for a value of its own */
export type AnswerDraft = { choice: Choice; text: string };

export type AnswerField = {
  key: AnswerKey;
  label: string;
  /** what a summary calls it */
  noun: string;
  /** every choice it has but not set */
  choices: { id: Choice; label: string }[];
} & ({ kind: "text" | "picture" | "slot" } | { kind: "figure"; min: number; max: number });

/** The largest figure the daemon takes, which clients still read as positive */
const LARGEST = 2 ** 31 - 1;

const figure = (
  key: AnswerKey,
  label: string,
  noun: string,
  min = 0,
  max = LARGEST
): AnswerField => ({
  key,
  label,
  noun,
  kind: "figure",
  choices: [
    { id: "real", label: "Real" },
    { id: "own", label: "Number" }
  ],
  min,
  max
});

/** The settings of what a group's members are told, in the order a form shows them */
export const ANSWER_FIELDS: AnswerField[] = [
  {
    key: "description",
    label: "Profile text",
    noun: "profile text",
    kind: "text",
    choices: [
      { id: "none", label: "No text" },
      { id: "own", label: "Own text" }
    ]
  },
  {
    key: "picture",
    label: "Profile picture",
    noun: "picture",
    kind: "picture",
    choices: [
      { id: "none", label: "No picture" },
      { id: "own", label: "Own picture" }
    ]
  },
  figure("upload_slots", "Upload slots", "upload slots"),
  figure("queue_length", "Queue length", "queue length"),
  {
    key: "free_slot",
    label: "Free upload slot",
    noun: "free slot",
    kind: "slot",
    choices: [
      { id: "real", label: "Real" },
      { id: "yes", label: "Yes" },
      { id: "no", label: "No" }
    ]
  },
  // set in KiB/s and told in bytes
  figure("upload_speed", "Upload speed (KiB/s)", "upload speed", 0, Math.floor(LARGEST / 1024)),
  figure("queue_place", "Place in queue", "place in queue", 1),
  {
    key: "refusal_reason",
    label: "Refusal message",
    noun: "refusal message",
    kind: "text",
    choices: [
      { id: "none", label: "Built-in" },
      { id: "own", label: "Own text" }
    ]
  }
];

/** The variables of the profile text and the refusal message, with what each stands for */
export const VARIABLES = {
  user: "Their username",
  group: "Their highest group",
  country: "Their country code",
  sent: "Size of everything sent",
  files_sent: "Files sent",
  people_sent_to: "Users sent to",
  sent_to_user: "Size of everything sent to them",
  files_sent_to_user: "Files sent to them",
  shared_files: "Shared files they see",
  shared_folders: "Shared folders they see",
  slots: "Upload slots they are shown",
  free_slot: "Free upload slot they are shown, yes or no",
  queue_length: "Queue length they are shown",
  time: "Date and time"
} satisfies Record<Schemas["TemplateVariable"], string>;

/** The built-in groups whose members' answers can be set, each setting an option of its own */
type AnswerGroup = typeof BUDDIES | typeof LEECHERS | typeof BLACKLISTED;

const ANSWER_GROUPS: AnswerGroup[] = [BUDDIES, LEECHERS, BLACKLISTED];

/** The built-in group with answers of its own named `name`, if it is one */
export const answerGroup = (name: string): AnswerGroup | null =>
  ANSWER_GROUPS.find((g) => g === name) ?? null;

/** The option that holds a setting of what a built-in group's members are told */
export const answerOption = (group: AnswerGroup, key: AnswerKey): OptionKey =>
  `transfers.groups.${group}.answers.${key}`;

const draftOf = (field: AnswerField, held: unknown): AnswerDraft => {
  if (held === null || held === undefined) return { choice: "unset", text: "" };
  if (field.kind === "text" || field.kind === "picture")
    return { choice: held === "" ? "none" : "own", text: String(held) };
  const word = field.choices.find((c) => c.id === held);
  return word ? { choice: word.id, text: "" } : { choice: "own", text: String(held) };
};

/** The draft of what a group's members are told */
export const answersDraft = (answers: Answers | null | undefined): Record<AnswerKey, AnswerDraft> =>
  Object.fromEntries(
    ANSWER_FIELDS.map((field) => [field.key, draftOf(field, valueAt(answers, field.key))])
    // the fields list every key, which a test holds them to
  ) as Record<AnswerKey, AnswerDraft>;

/** What the options hold for `draft`, null for not set, or why it can't be saved */
const valueOf = (
  field: AnswerField,
  { choice, text }: AnswerDraft
): { value: unknown } | { error: string } => {
  if (choice === "unset") return { value: null };
  if (choice === "none") return { value: "" };
  if (choice !== "own") return { value: choice };
  if (!text.trim())
    return {
      error: field.kind === "picture" ? "Choose a profile picture" : `${field.label} is empty`
    };
  if (field.kind !== "figure") return { value: text };
  const n = countIn(text, field.label, field.min);
  if (typeof n === "string") return { error: n };
  return n !== null && n > field.max
    ? { error: `${field.label} must be at most ${field.max}` }
    : { value: n };
};

/**
 * What a save of the answers does: the settings that changed, null for one no longer set, and
 * what becomes of the picture's file, which the picture's own route keeps
 */
export type AnswersChange = { changed: Answers; picture: "upload" | "remove" | null };

/**
 * The change from the answers `was` to `draft`, `picked` when the form holds a picture not
 * uploaded yet, or what is wrong with the first setting that can't be saved
 */
export const answersChange = (
  was: Answers | null | undefined,
  draft: Record<AnswerKey, AnswerDraft>,
  picked: boolean
): AnswersChange | { error: string } => {
  const changed: Answers = {};
  let picture: AnswersChange["picture"] = null;
  for (const field of ANSWER_FIELDS) {
    const held = valueAt(was, field.key) ?? null;
    const drafted = draft[field.key];
    if (field.kind === "picture" && drafted.choice === "own" && picked) {
      picture = "upload";
      continue;
    }
    const next = valueOf(field, drafted);
    if ("error" in next) return next;
    if (next.value === held) continue;
    if (field.kind === "picture" && next.value === null) picture = "remove";
    else changed[field.key] = next.value;
  }
  return { changed, picture };
};

/**
 * What a group sets of what its members are told, as a summary names it; nothing for none. A
 * setting that is as `stock` gives it, the group's own default, is left out
 */
export const answerNouns = (
  answers: Answers | null | undefined,
  stock: (key: AnswerKey) => unknown = () => null
): string[] =>
  ANSWER_FIELDS.filter((f) => (valueAt(answers, f.key) ?? null) !== (stock(f.key) ?? null)).map(
    (f) => f.noun
  );

/** `text` with the variable `name` in place of what is selected, and where the caret goes */
export const withVariable = (text: string, name: string, start: number, end: number) => {
  const variable = `{{${name}}}`;
  return {
    text: text.slice(0, start) + variable + text.slice(end),
    caret: start + variable.length
  };
};
