/** Who the demo is signed in as, the built-in administrator, and the account's sessions and tokens */

import type { Schemas } from "../src/lib/api/client.ts";
import { ago, ahead } from "./clock.ts";
import { address } from "./names.ts";
import { get, json, type Route } from "./router.ts";

/** The built-in administrator, signed in with a browser session so every control shows */
const principal: Schemas["CurrentPrincipal"] = {
  name: "reseek",
  role: "Administrator",
  subject: "local:reseek",
  via: { kind: "local" },
  provider: null,
  session: { id: "demo-session", createdAt: ago(90), expiresAt: ahead(60 * 24 * 30) }
};

const token = (
  n: number,
  name: string,
  role: Schemas["Role"],
  rest: Partial<Schemas["Token"]> = {}
): Schemas["Token"] => ({
  id: `0d3f7a2e-91c4-4b8e-a1f6-${String(n).padStart(12, "0")}`,
  name,
  owner: "local:reseek",
  prefix: (n * 48_271 * 2_147_483_647).toString(36).slice(0, 8),
  grantedRole: role,
  role,
  createdAt: ago(60 * 24 * (40 - n * 7)),
  expiresAt: null,
  lastUsedAt: ago(n * 17),
  lastUsedIp: address(n + 40),
  cidr: null,
  ...rest
});

const TOKENS: Schemas["Token"][] = [
  token(1, "beets import", "ReadWrite"),
  token(2, "home dashboard", "ReadOnly", { cidr: "192.0.2.0/24" }),
  token(3, "backup script", "Administrator", { expiresAt: ahead(60 * 24 * 9) }),
  token(4, "old phone", "ReadOnly", { lastUsedAt: ago(60 * 24 * 33), lastUsedIp: address(5) })
];

const SESSIONS: Schemas["Session"][] = [
  {
    id: "demo-session",
    name: "reseek",
    subject: "local:reseek",
    role: "Administrator",
    via: { kind: "local" },
    current: true,
    createdAt: ago(90),
    lastSeenAt: ago(0),
    ip: address(2),
    userAgent: "Mozilla/5.0 (X11; Linux x86_64; rv:146.0) Gecko/20100101 Firefox/146.0"
  },
  {
    id: "phone-session",
    name: "reseek",
    subject: "local:reseek",
    role: "Administrator",
    via: { kind: "local" },
    current: false,
    createdAt: ago(60 * 26),
    lastSeenAt: ago(55),
    ip: address(9),
    userAgent:
      "Mozilla/5.0 (iPhone; CPU iPhone OS 19_1 like Mac OS X) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/19.1 Mobile/15E148 Safari/604.1"
  }
];

export const sessionRoutes: Route[] = [
  get("/api/v0/session", () => principal),
  get("/api/v0/session/providers", () => ({
    local: { enabled: true },
    oidc: [],
    proxy: { enabled: false },
    trustedNetwork: false
  })),
  json("post", "/api/v0/session/logout", () => ({ redirect: null })),
  json("post", "/api/v0/session/file-token", () => ({ token: "demo", expiresAt: ahead(5) })),
  get("/api/v0/sessions", () => SESSIONS),
  get("/api/v0/tokens", () => [
    ...TOKENS.map((t) => ({ ...t, source: "api" as const })),
    {
      name: "prometheus",
      role: "ReadOnly" as const,
      cidr: "198.51.100.0/24",
      source: "config" as const
    }
  ]),
  json("post", "/api/v0/tokens", ({ body }) => ({
    secret: "rsk_demo_0123456789abcdefghijklmnopqrstuv",
    token: token(9, body.name, body.role, {
      cidr: body.cidr ?? null,
      lastUsedAt: null,
      lastUsedIp: null
    })
  })),
  json(
    "put",
    "/api/v0/tokens/{id}",
    ({ path }) => TOKENS.find((t) => t.id === path.id) ?? TOKENS[0]
  )
];
