import { expect, type Page, test } from "@playwright/test";

import type { Schemas } from "../../src/lib/api/client";
import type { NetworkProfile } from "../support/perf/network";
import { scenario } from "../support/perf/scenario";

/** The page's main area once nothing in it is a placeholder for content still loading */
const SETTLED = "main:not(:has(.animate-pulse))";

const SHELL = 'nav[aria-label="Screens"]';
const DASHBOARD = `${SETTLED} section[aria-label="Current activity"]`;

/** A screen, and the part of it that is there once its content is */
type Screen = { name: string; path: string; content: string };

const SCREENS: Screen[] = [
  { name: "downloads", path: "/downloads", content: 'input[aria-label="Filter downloads"]' },
  { name: "uploads", path: "/uploads", content: 'input[aria-label="Filter uploads"]' },
  { name: "searches", path: "/searches", content: 'input[aria-label="Search to add to wishlist"]' },
  { name: "chat", path: "/chat", content: '[role=grid][aria-label="Rooms and conversations"]' },
  { name: "users", path: "/users", content: 'nav[aria-label="Users"]' },
  { name: "settings", path: "/system/settings", content: 'nav[aria-label="Settings sections"]' },
  { name: "files", path: "/system/files", content: 'nav[aria-label="Path"]' }
];

/** What the daemon answers a call of its API with */
const read = async <T>(page: Page, path: string): Promise<T> => {
  const response = await page.request.get(`api/v0/${path}`);
  if (!response.ok()) throw new Error(`${path} was answered ${response.status()}`);
  // the daemon's own answer to a call the schema types
  return (await response.json()) as T;
};

/** The results of a search the daemon holds that has finished, if it holds one */
const finishedSearch = async (page: Page): Promise<Screen | null> => {
  const searches = await read<Schemas["Search"][]>(page, "searches");
  const search = searches.find(
    (s) => !["requested", "queued", "inProgress"].includes(s.state) && s.responseCount > 0
  );
  return search ? { name: "search results", path: `/searches/${search.id}`, content: "h2" } : null;
};

/** The shares of a user the daemon knows, if it knows one */
const knownShares = async (page: Page): Promise<Screen | null> => {
  const { items } = await read<Schemas["Page_UserSummary"]>(page, "users?limit=1");
  const user = items[0];
  return user
    ? {
        name: "browse",
        path: `/users/${encodeURIComponent(user.username)}/shares`,
        content: 'nav[aria-label="Profile"]'
      }
    : null;
};

/**
 * Loads `screen` in a fresh document with nothing cached, then leaves for the dashboard and
 * comes back, each timed until its content is drawn
 */
const coldThenBack = async (page: Page, network: NetworkProfile, screen: Screen) => {
  const content = `${SETTLED} ${screen.content}`;
  await scenario(
    page,
    `load ${network} ${screen.name} cold`,
    (probe) => probe.load("cold", { content }, `./#${screen.path}`),
    { network }
  );
  await page.getByRole("link", { name: "Dashboard", exact: true }).click();
  await expect(page.locator(DASHBOARD)).toBeVisible();
  await scenario(
    page,
    `load ${network} ${screen.name} return`,
    (probe) => probe.drawn("return", { content }, () => page.goBack()),
    { network }
  );
};

for (const network of ["loopback", "remote"] as const) {
  test.describe(network, () => {
    test("boots to the shell and the dashboard", async ({ page }) => {
      await scenario(
        page,
        `load ${network} boot`,
        (probe) => probe.load("boot", { shell: SHELL, dashboard: DASHBOARD }, "./#/dashboard"),
        { network }
      );
    });

    for (const screen of SCREENS) {
      test(`opens ${screen.name} cold and on return`, ({ page }) =>
        coldThenBack(page, network, screen));
    }

    test("opens a finished search's results cold and on return", async ({ page }) => {
      const screen = await finishedSearch(page);
      test.skip(!screen, "the daemon holds no finished search with results");
      if (screen) await coldThenBack(page, network, screen);
    });

    test("opens a user's shares cold and on return", async ({ page }) => {
      const screen = await knownShares(page);
      test.skip(!screen, "the daemon knows no user");
      if (screen) await coldThenBack(page, network, screen);
    });

    test.describe("signed out", () => {
      test.use({ storageState: { cookies: [], origins: [] } });

      test("boots to the login form", async ({ page }) => {
        await scenario(
          page,
          `load ${network} login`,
          (probe) => probe.load("boot", { form: "#username" }, "./#/dashboard"),
          { network }
        );
      });
    });
  });
}
