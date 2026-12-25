/** Our own profile as other users see it, and its picture */

import type { Schemas } from "../src/lib/api/client.ts";
import { valueAt } from "../src/lib/config/values.ts";
import { options } from "./application.ts";
import { ME } from "./names.ts";
import { bytes, get, json, type Route } from "./router.ts";
import { picture } from "./users.ts";

const changed = (): Schemas["OptionsChanged"] => ({
  applied: [],
  reconnectRequired: [],
  restartRequired: [],
  optionsRevision: options().revision
});

const fromFile = { layer: "file" as const, file: "config.toml" };

export const profileRoutes: Route[] = [
  get("/api/v0/profile", () => ({
    description: String(valueAt(options().values, "soulseek.description")),
    interests: valueAt(options().values, "soulseek.interests") as Schemas["Interests"],
    hasPicture: true,
    pictureUrl: "/api/v0/profile/picture",
    freeUploadSlot: false,
    queueLength: 9,
    uploadSlots: 4,
    optionsRevision: options().revision,
    sources: { description: fromFile, liked: fromFile, hated: fromFile, picture: fromFile }
  })),
  json("put", "/api/v0/profile", changed),
  json("put", "/api/v0/profile/interests", changed),
  bytes("get", "/api/v0/profile/picture", () => picture(ME))
];
