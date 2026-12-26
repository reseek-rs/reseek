import type { Page } from "@playwright/test";

import type { Schemas } from "../../../src/lib/api/client";
import { user } from "../fakes.ts";
import { between, pick, seeded, username } from "./random.ts";

const USERS = 5_000;
/** The most users the daemon gives in one page */
const PAGE_MAX = 500;

const PRESENCE = ["Offline", "Offline", "Away", "Online"] as const;
const COUNTRIES = ["NL", "DE", "US", "FR", "JP", "BR"] as const;

/**
 * Answers the list of users with a directory of 5,000, a page at a time as the daemon gives
 * them, of those whose name holds `q` and whose presence is the one asked for. None is blocked or
 * a buddy, and they keep one order whatever the sort asked for
 */
export const manyUsers = async (page: Page) => {
  const random = seeded(4);
  const users = Array.from({ length: USERS }, (_, n) =>
    user(username(n), {
      presence: pick(random, PRESENCE),
      countryCode: pick(random, COUNTRIES),
      activeTransfers: random() < 0.02 ? between(random, 1, 8) : 0,
      unreadMessages: random() < 0.01 ? 1 : 0
    })
  );
  await page.route(
    (url) => url.pathname.endsWith("/api/v0/users"),
    (route) => {
      const query = new URL(route.request().url()).searchParams;
      const q = query.get("q")?.toLowerCase();
      const presence = query.get("presence");
      const none = query.get("blocked") === "true" || query.get("buddy") === "true";
      const found = users.filter(
        (u) =>
          !none &&
          (!q || u.username.toLowerCase().includes(q)) &&
          (!presence || u.presence === presence)
      );
      const offset = Number(query.get("offset") ?? 0);
      const limit = Math.min(Number(query.get("limit") ?? 50), PAGE_MAX);
      return route.fulfill({
        json: {
          items: found.slice(offset, offset + limit),
          total: found.length
        } satisfies Schemas["Page_UserSummary"]
      });
    }
  );
};
