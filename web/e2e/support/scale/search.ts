import type { Page } from "@playwright/test";

import type { Schemas } from "../../../src/lib/api/client";
import { response } from "../fakes.ts";
import { between, seeded, sharedFile, username } from "./random.ts";
import type { FakeStream } from "./stream.ts";

type Search = Schemas["Search"];

const USERS = 250;
const FILES = 100;
/** A user's files sit in albums of this many */
const ALBUM = 25;
/** How long the responses take to come */
const OVER_MS = 10_000;
/** How many responses come between two counts of them on the list of searches */
const COUNTED_EVERY = 5;

/** Every user's response, 25,000 files in all */
const responses = () => {
  const random = seeded(2);
  return Array.from({ length: USERS }, (_, u) => {
    const user = username(u);
    const files = Array.from({ length: FILES }, (_, n) =>
      sharedFile(user, Math.floor(n / ALBUM), n % ALBUM)
    );
    return {
      ...response(user, between(random, 50_000, 8_000_000), files, between(random, 5, 60) * 1e6),
      hasFreeUploadSlot: random() < 0.7,
      queueLength: between(random, 0, 40)
    };
  });
};

/**
 * Answers a search the page starts: 250 users' responses, 25,000 files, come on the stream over
 * about ten seconds, then the search completes and its stored responses can be read. The stream
 * says the daemon is connected, so the page lets a search start
 */
export const streamedSearch = async (page: Page, stream: FakeStream) => {
  const all = responses();
  let search: Search | null = null;
  let sent = 0;
  stream.snapshot("search", () => [{ type: "search.list", data: search ? [search] : [] }]);
  stream.every(OVER_MS / USERS, () => {
    const next = all[sent];
    if (!search || !next) return;
    sent += 1;
    stream.send(`search:${search.id}`, [
      { type: "search.response", data: { searchId: search.id, response: next } }
    ]);
    search.responseCount = sent;
    search.fileCount = sent * FILES;
    if (sent === USERS) {
      search.state = "Completed, TimedOut";
      search.endedAt = new Date().toISOString();
    }
    if (sent === USERS || sent % COUNTED_EVERY === 0) {
      stream.send("search", [{ type: "search.update", data: search }]);
    }
  });
  await page.route(
    (url) => /\/api\/v0\/searches(\/[0-9a-f-]{36}(\/responses)?)?$/.test(url.pathname),
    (route) => {
      const { pathname } = new URL(route.request().url());
      if (route.request().method() === "POST") {
        // the page's own request, which the same schema types
        const asked = route.request().postDataJSON() as Schemas["SearchRequest"];
        search = {
          id: asked.id ?? "00000000-0000-4000-8000-000000000000",
          searchText: asked.searchText,
          token: 1,
          state: "InProgress",
          startedAt: new Date().toISOString(),
          endedAt: null,
          responseCount: 0,
          fileCount: 0,
          lockedFileCount: 0,
          responseBytes: 0,
          responses: null,
          scope: asked.scope ?? { type: "network", subjects: [] }
        };
        sent = 0;
        return route.fulfill({ status: 201, json: search });
      }
      if (pathname.endsWith("/searches")) return route.fulfill({ json: search ? [search] : [] });
      if (!search) return route.fulfill({ status: 404, json: { error: "not_found" } });
      if (pathname.endsWith("/responses")) return route.fulfill({ json: all.slice(0, sent) });
      return route.fulfill({ json: search });
    }
  );
};
