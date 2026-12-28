/** Our own profile as other users see it, its picture, and what groups are told in its place */

import type { Schemas } from "../src/lib/api/client.ts";
import { valueAt } from "../src/lib/config/values.ts";
import { options } from "./application.ts";
import { ME } from "./names.ts";
import { bytes, get, json, type Route } from "./router.ts";
import { byName, groupList, GROUPS, picture } from "./users.ts";

const changed = (): Schemas["OptionsChanged"] => ({
  applied: [],
  reconnectRequired: [],
  restartRequired: [],
  optionsRevision: options().revision
});

const fromFile = { layer: "file" as const, file: "config.toml" };

/** The figures everyone is told */
const FIGURES = { uploadSlots: 4, freeUploadSlot: false, queueLength: 9 };

/** What the options set for the members of the group `name` */
const answersOf = (name: string) => {
  const groups = valueAt(options().values, "transfers.groups");
  return (valueAt(groups, `${name}.answers`) ??
    valueAt(groups, `user_defined.${name}.answers`) ??
    {}) as Record<string, unknown>;
};

const pictureUrl = (name: string) => `/api/v0/groups/${name}/picture`;

const groupAnswers = (name: string): Schemas["GroupAnswers"] => {
  const set = answersOf(name);
  return {
    description: set.description as string | null,
    picture:
      typeof set.picture !== "string"
        ? null
        : set.picture
          ? { kind: "file", url: pictureUrl(name) }
          : { kind: "none" },
    uploadSlots: set.upload_slots as Schemas["Figure"] | null,
    queueLength: set.queue_length as Schemas["Figure"] | null,
    freeSlot: set.free_slot as Schemas["FreeSlot"] | null,
    uploadSpeed: set.upload_speed as Schemas["Figure"] | null,
    queuePlace: set.queue_place as Schemas["Figure"] | null,
    refusalReason: set.refusal_reason as string | null
  };
};

/** Who a preview is for, with the groups they are in, highest first */
type Reader = {
  username: string;
  groups: string[];
  blocked: boolean;
  countryCode: string | null;
  sent: string;
};

/** The figures blocked users are told */
const BLOCKED_FIGURES = { uploadSlots: 0, freeUploadSlot: false, queueLength: 2147483647 };

/**
 * Our profile as a user is sent it: each value from the first of their groups to set it, and for a
 * blocked user from none
 */
const preview = ({
  username,
  groups: all,
  blocked,
  countryCode,
  sent
}: Reader): Schemas["ProfilePreview"] => {
  const groups = blocked ? [] : all;
  const real = blocked ? BLOCKED_FIGURES : FIGURES;
  const from = (key: string) => groups.find((name) => (answersOf(name)[key] ?? null) !== null);
  const told = (key: string) => {
    const group = from(key);
    return group === undefined ? undefined : answersOf(group)[key];
  };
  const figure = (key: string, unset: number) => {
    const set = told(key);
    return typeof set === "number" ? set : unset;
  };
  const uploadSlots = figure("upload_slots", real.uploadSlots);
  const queueLength = figure("queue_length", real.queueLength);
  const freeSlot = told("free_slot") ?? "real";
  const variables: Record<string, string> = {
    user: username,
    group: from("description") ?? "default",
    country: countryCode ?? "unknown",
    sent_to_user: sent,
    shared_files: "18406",
    slots: String(uploadSlots),
    queue_length: String(queueLength)
  };
  const picture = told("picture");
  const pictureFrom = from("picture");
  return {
    username,
    group: groups[0] ?? "default",
    blocked,
    countryCode,
    description: String(
      told("description") ?? valueAt(options().values, "soulseek.description")
    ).replaceAll(/\{\{([a-z_]+)\}\}/g, (typed, name: string) => variables[name] ?? typed),
    pictureUrl:
      picture === "" ? null : pictureFrom ? pictureUrl(pictureFrom) : "/api/v0/profile/picture",
    uploadSlots,
    freeUploadSlot: freeSlot === "real" ? real.freeUploadSlot : freeSlot === "yes",
    queueLength,
    sources: {
      description: from("description") ?? null,
      picture: pictureFrom ?? null,
      uploadSlots: from("upload_slots") ?? null,
      freeUploadSlot: from("free_slot") ?? null,
      queueLength: from("queue_length") ?? null
    }
  };
};

const userPreview = (username: string) => {
  const user = byName(username);
  return preview({
    username,
    groups: user.groups.map((g) => g.name),
    blocked: !!user.block,
    countryCode: user.countryCode ?? null,
    sent: "3.2 GiB"
  });
};

/** The preview for a user made up, who is in exactly the groups `chosen`, or `blocked` */
const groupPreview = (chosen: string[], blocked: boolean) => {
  const ranked = ["privileged", ...groupList().groups.map((g) => g.name)].filter(
    (name) => name !== "default" && chosen.includes(name)
  );
  const countries = ranked.flatMap((name) => GROUPS.find((g) => g.name === name)?.countries ?? []);
  return preview({
    username: ME,
    groups: ranked,
    blocked,
    countryCode: countries[0] ?? null,
    sent: "0 B"
  });
};

export const profileRoutes: Route[] = [
  get("/api/v0/profile", () => ({
    description: String(valueAt(options().values, "soulseek.description")),
    interests: valueAt(options().values, "soulseek.interests") as Schemas["Interests"],
    hasPicture: true,
    pictureUrl: "/api/v0/profile/picture",
    ...FIGURES,
    optionsRevision: options().revision,
    sources: { description: fromFile, liked: fromFile, hated: fromFile, picture: fromFile }
  })),
  json("put", "/api/v0/profile", changed),
  json("put", "/api/v0/profile/interests", changed),
  bytes("get", "/api/v0/profile/picture", () => picture(ME)),
  get("/api/v0/profile/preview", ({ query }) =>
    groupPreview(query.getAll("group"), query.get("blocked") === "true")
  ),
  get("/api/v0/profile/preview/{username}", ({ path, query }) =>
    userPreview(query.get("username") ?? path.username)
  ),
  get("/api/v0/groups/{name}/answers", ({ path }) => groupAnswers(path.name)),
  bytes("get", "/api/v0/groups/{name}/picture", ({ path }) => picture(path.name))
];
