import { join } from "node:path";

/**
 * Where the session cookie of the daemon of the worker `index` is kept, logged in by the global
 * setup, in the directory it names in E2E_SESSIONS
 */
export const session = (index: number) =>
  join(process.env.E2E_SESSIONS ?? "", `session-${index}.json`);
