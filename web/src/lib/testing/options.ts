import type { ConfigView } from "#lib/config/fields.js";
import fixture from "#lib/config/fixtures/view.json";
import { valueAt, withValueAt } from "#lib/config/values.js";

import { written } from "./fixtures";

/**
 * The daemon's options for a test's network: the default ones with `values` set and remote
 * configuration on. `answer` gives the view and takes saves to the file, refusing one made
 * against options changed since; it is undefined for any other request
 */
export const fakeOptions = (values: Record<string, unknown> = {}) => {
  let view = structuredClone(fixture) as unknown as ConfigView;
  let changes = 0;
  /** Changes options, as a save or another admin does */
  const change = (set: Record<string, unknown>) => {
    const values = Object.entries(set).reduce<unknown>(
      (all, [key, value]) => withValueAt(all, key, value),
      view.values
    );
    changes += 1;
    view = { ...view, values, revision: `options ${changes}` } as ConfigView;
  };
  change({ remote_configuration: true, ...values });
  return {
    change,
    value: (key: string) => valueAt(view.values, key),
    answer: (url: URL, method: string, body: unknown) => {
      if (url.pathname.endsWith("/api/v0/options/view")) return view;
      if (method !== "PATCH" || !url.pathname.endsWith("/api/v0/options/file")) return undefined;
      const sent = body as { optionsRevision: string; set: Record<string, unknown> };
      if (sent.optionsRevision !== view.revision) {
        return {
          status: 409,
          body: { error: "The options changed since they were read", detail: view.revision }
        };
      }
      change(sent.set);
      return written({ optionsRevision: view.revision });
    }
  };
};
