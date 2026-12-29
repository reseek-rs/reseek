import type { Schemas } from "#lib/api/client.js";

/** A role in words */
export const ROLE_NAME: Record<Schemas["Role"], string> = {
  readOnly: "ReadOnly",
  readWrite: "ReadWrite",
  administrator: "Administrator"
};
