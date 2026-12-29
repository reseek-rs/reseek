import type { Schemas } from "#lib/api/client.js";

type Presence = Schemas["UserPresence"];

/** A presence in words */
export const PRESENCE_NAME: Record<Presence, string> = {
  online: "Online",
  away: "Away",
  offline: "Offline"
};

/** A presence in words, "Unknown" when there is none */
export const presenceName = (presence: Presence | null | undefined) =>
  presence ? PRESENCE_NAME[presence] : "Unknown";
