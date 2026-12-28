import type { Schemas } from "#lib/api/client.js";
import type { OptionKey } from "#lib/config/keys.js";
import { columnOf, type Described, fieldOf, NOT_SET } from "#lib/config/sections.js";
import { valueAt } from "#lib/config/values.js";
import { capital } from "#lib/format.js";

import { BUDDIES, countIn, LEECHERS, USER_DEFINED } from "./groups";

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

type AnswerKind = "text" | "picture" | "slot" | "figure";

/** Every choice a setting of each kind has but not set */
export const CHOICES: Record<AnswerKind, Exclude<Choice, "unset">[]> = {
  text: ["none", "own"],
  picture: ["none", "own"],
  slot: ["real", "yes", "no"],
  figure: ["real", "own"]
};

/** What `choice` is called for a setting described by `field` */
export const choiceLabel = (field: Described, choice: Choice): string => {
  switch (choice) {
    case "unset":
      return capital(field.placeholder ?? NOT_SET);
    case "none":
      return field.empty ?? "None";
    case "real":
      return "Real";
    case "yes":
      return "Yes";
    case "no":
      return "No";
    case "own":
      return "Custom";
    default:
      return choice satisfies never;
  }
};

export type AnswerField = {
  key: AnswerKey;
  kind: AnswerKind;
  /** what a summary calls it */
  noun: string;
};

/** The settings of what a group's members are told, in the order a form shows them */
export const ANSWER_FIELDS: AnswerField[] = [
  { key: "description", kind: "text", noun: "profile text" },
  { key: "picture", kind: "picture", noun: "picture" },
  { key: "upload_slots", kind: "figure", noun: "upload slots" },
  { key: "queue_length", kind: "figure", noun: "queue length" },
  { key: "free_slot", kind: "slot", noun: "free slot" },
  { key: "upload_speed", kind: "figure", noun: "upload speed" },
  { key: "queue_place", kind: "figure", noun: "place in queue" },
  { key: "refusal_reason", kind: "text", noun: "limit message" }
];

/** The variables of the profile text and the limit message, with what each stands for */
export const VARIABLES = {
  user: "Username",
  group: "Group this text belongs to",
  country: "Country code",
  sent: "Total size sent",
  files_sent: "Files sent",
  people_sent_to: "Users sent to",
  sent_to_user: "Size sent to the user",
  files_sent_to_user: "Files sent to the user",
  shared_files: "Shared files visible to the user",
  shared_folders: "Shared folders visible to the user",
  slots: "Upload slots",
  free_slot: "Free upload slot, yes or no",
  queue_length: "Queue length",
  time: "Date and time"
} satisfies Record<Schemas["TemplateVariable"], string>;

/** The built-in groups whose members' answers can be set, each setting an option of its own */
type AnswerGroup = typeof BUDDIES | typeof LEECHERS;

const ANSWER_GROUPS: AnswerGroup[] = [BUDDIES, LEECHERS];

/** The built-in group with answers of its own named `name`, if it is one */
export const answerGroup = (name: string): AnswerGroup | null =>
  ANSWER_GROUPS.find((g) => g === name) ?? null;

/** The option that holds a setting of what a built-in group's members are told */
export const answerOption = (group: AnswerGroup, key: AnswerKey): OptionKey =>
  `transfers.groups.${group}.answers.${key}`;

/**
 * The settings page's field for a setting of what the members of `group` are told, a user-defined
 * one or a new one too
 */
export const answerField = (group: string, key: AnswerKey): Described => {
  const builtin = answerGroup(group);
  return builtin ? fieldOf(answerOption(builtin, key)) : columnOf(USER_DEFINED, `answers.${key}`);
};

const draftOf = (field: AnswerField, held: unknown): AnswerDraft => {
  if (held === null || held === undefined) return { choice: "unset", text: "" };
  if (field.kind === "text" || field.kind === "picture")
    return { choice: held === "" ? "none" : "own", text: String(held) };
  const word = CHOICES[field.kind].find((c) => c === held);
  return word ? { choice: word, text: "" } : { choice: "own", text: String(held) };
};

/** The draft of what a group's members are told */
export const answersDraft = (answers: Answers | null | undefined): Record<AnswerKey, AnswerDraft> =>
  Object.fromEntries(
    ANSWER_FIELDS.map((field) => [field.key, draftOf(field, valueAt(answers, field.key))])
    // the fields list every key, which a test holds them to
  ) as Record<AnswerKey, AnswerDraft>;

/** What the options hold for `draft`, null for not set, or why it can't be saved */
const valueOf = (
  group: string,
  { key, kind }: AnswerField,
  { choice, text }: AnswerDraft
): { value: unknown } | { error: string } => {
  if (choice === "unset") return { value: null };
  if (choice === "none") return { value: "" };
  if (choice !== "own") return { value: choice };
  const field = answerField(group, key);
  if (!text.trim())
    return { error: kind === "picture" ? "Choose a profile picture" : `${field.label} is empty` };
  if (kind !== "figure") return { value: text };
  const n = countIn(text, field);
  return typeof n === "string" ? { error: n } : { value: n };
};

/**
 * What a save of the answers does: the settings that changed, null for one no longer set, and
 * what becomes of the picture's file, which the picture's own route keeps
 */
export type AnswersChange = { changed: Answers; picture: "upload" | "remove" | null };

/**
 * The change of `group` from the answers `was` to `draft`, `picked` when the form holds a picture
 * not uploaded yet, or what is wrong with the first setting that can't be saved
 */
export const answersChange = (
  group: string,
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
    const next = valueOf(group, field, drafted);
    if ("error" in next) return next;
    if (next.value === held) continue;
    if (field.kind === "picture" && next.value === null) picture = "remove";
    else changed[field.key] = next.value;
  }
  return { changed, picture };
};

/** What a group sets of what its members are told, as a summary names it; nothing for none */
export const answerNouns = (answers: Answers | null | undefined): string[] =>
  ANSWER_FIELDS.filter((f) => (valueAt(answers, f.key) ?? null) !== null).map((f) => f.noun);

/** `text` with the variable `name` in place of what is selected, and where the caret goes */
export const withVariable = (text: string, name: string, start: number, end: number) => {
  const variable = `{{${name}}}`;
  return {
    text: text.slice(0, start) + variable + text.slice(end),
    caret: start + variable.length
  };
};
