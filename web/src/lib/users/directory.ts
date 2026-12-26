import type { Schemas } from "#lib/api/client.js";
import { choiceField, type Field, flagField, textField } from "#lib/lists/address.svelte.js";

const PRESENCES: Schemas["UserPresence"][] = ["Online", "Away", "Offline"];

/** A group's name as written, which may be any text the configuration gives it */
const groupField: Field<string> = {
  name: "group",
  read: (raw) => raw ?? "",
  write: (value) => value
};

/**
 * The directory's filters in a users address: `q`, `blocked=1`, `buddies=1`, `presence`, `group`
 * and `has=transfers`
 */
export const DIRECTORY_FIELDS = {
  q: textField("q"),
  blocked: flagField("blocked"),
  buddies: flagField("buddies"),
  presence: choiceField("presence", PRESENCES),
  group: groupField,
  hasTransfers: flagField("has", "transfers")
};
