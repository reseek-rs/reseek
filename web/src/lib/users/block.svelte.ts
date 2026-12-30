import { api, byUser, type Schemas } from "#lib/api/client.js";
import { app } from "#lib/app.svelte.js";
import { toast } from "#lib/feedback/toast.svelte.js";
import { ago, listText, plural } from "#lib/format.js";
import { call } from "#lib/request.js";

import { shown } from "./actions";
import { users } from "./users.svelte";

export type BlockScope = Schemas["BlockScope"];
export type BlockRequest = Schemas["BlockRequest"];

/** What a block stops the user from, in the order the dialog lists it */
export const STOP_SCOPES: ScopeText[] = [
  { scope: "uploads", label: "Refuse uploads", noun: "uploads" },
  { scope: "searches", label: "Withhold search results", noun: "search results" },
  { scope: "browse", label: "Refuse share browsing", noun: "browsing" },
  { scope: "messages", label: "Ignore private messages", noun: "private messages" },
  { scope: "rooms", label: "Hide room messages", noun: "room messages" }
];

/** What a block may do besides, off unless chosen */
export const ALSO_SCOPES: ScopeText[] = [
  { scope: "downloads", label: "Cancel downloads from them", noun: "downloads" },
  { scope: "distributed", label: "Remove from distributed network", noun: "distributed search" }
];

/** A scope with the box that ticks it and the name a summary lists it by */
type ScopeText = { scope: BlockScope; label: string; noun: string };

const ALL = [...STOP_SCOPES, ...ALSO_SCOPES].map((s) => s.scope);

/** What `scopes` block, in a few words, null for nothing */
export const blocksText = (scopes: readonly BlockScope[]): string | null => {
  if (!scopes.length) return null;
  if (ALL.every((scope) => scopes.includes(scope))) return "Blocks everything";
  const nouns = [...STOP_SCOPES, ...ALSO_SCOPES]
    .filter((s) => scopes.includes(s.scope))
    .map((s) => s.noun);
  return `Blocks ${listText(nouns)}`;
};

/** The scopes that hide what a user says and nothing else */
export const CHAT_SCOPES: BlockScope[] = ["messages", "rooms"];

/** The addresses typed in a box, split at spaces and commas */
export const addressesIn = (text: string): string[] => text.split(/[\s,]+/).filter(Boolean);

/** The address the server last gave for `username`, asked of it when none is cached */
export const addressOf = async (username: string): Promise<string | null> => {
  const cached = users.get(username)?.endpoint;
  if (cached) return cached.address;
  const outcome = await call(() =>
    api.GET("/api/v0/users/{username}/endpoint", { params: byUser(username) })
  );
  return outcome.ok ? outcome.data.address : null;
};

/** Whether a block's end has passed, which a list read before then still shows */
export const blockEnded = (block: Schemas["Block"], now: number) =>
  !!block.expiresAt && Date.parse(block.expiresAt) <= now;

/** When a block ends, for a line about it: "ends in 3 days", "ends Mar 14", "expired"; null when never */
export const blockEnd = (block: Schemas["Block"], now: number): string | null => {
  if (!block.expiresAt) return null;
  return blockEnded(block, now) ? "expired" : `ends ${ago(block.expiresAt, now)}`;
};

/** The scopes a new block starts with: `blocking.default_scopes` from the options in effect */
export const defaultScopes = (): BlockScope[] => {
  const configured = app.option("blocking.default_scopes");
  return Array.isArray(configured)
    ? ALL.filter((scope) => configured.includes(scope))
    : STOP_SCOPES.map((s) => s.scope);
};

type Ask = {
  usernames: string[];
  /** scopes ticked besides the defaults, such as `uploads` for Deny and block */
  add?: BlockScope[];
};

/** The one block dialog of the page: who it asks about, while it is open */
class Blocking {
  asked = $state.raw<Ask | null>(null);
  open = $state(false);

  /** Opens the dialog for one user or several */
  ask(who: string | string[], add?: BlockScope[]) {
    this.asked = { usernames: typeof who === "string" ? [who] : who, add };
    this.open = true;
  }
}

export const blocking = new Blocking();

/** Blocks `username` as `request` says, then refreshes what the page knows of them */
export const block = async (username: string, request: BlockRequest) => {
  const outcome = await call(() =>
    api.PUT("/api/v0/users/{username}/block", { params: byUser(username), body: request })
  );
  if (outcome.ok) await users.load(username, { fresh: true });
  return outcome;
};

/**
 * Lifts the block on `username`, giving back the request that makes the same block again (its
 * reason, scopes and end), null when none was held or it had ended. The failure is toasted
 */
const lift = async (username: string): Promise<{ ok: boolean; again: BlockRequest | null }> => {
  await users.load(username);
  const was = users.get(username)?.block;
  const outcome = await shown(username, { block: null }, () =>
    call(() => api.DELETE("/api/v0/users/{username}/block", { params: byUser(username) }))
  );
  if (!outcome.ok) {
    toast(`${username}: ${outcome.error}`, "error");
    return { ok: false, again: null };
  }
  await users.load(username, { fresh: true });
  return {
    ok: true,
    again:
      was && !blockEnded(was, Date.now())
        ? {
            reason: was.reason,
            scopes: was.scopes,
            addresses: was.addresses,
            expiresAt: was.expiresAt,
            cancelTransfers: false
          }
        : null
  };
};

/** How long the toast after an unblock offers to undo it */
export const UNBLOCK_UNDO_MS = 5_000;

/**
 * Unblocks the users in `usernames` one after another, then says so in one toast whose Undo
 * makes each block again as it was
 */
export const unblockMany = async (usernames: string[]) => {
  const lifted: { username: string; again: BlockRequest }[] = [];
  let done = 0;
  for (const username of usernames) {
    const { ok, again } = await lift(username);
    if (ok) done += 1;
    if (again) lifted.push({ username, again });
  }
  if (!done) return;
  toast(
    done === 1 && usernames.length === 1
      ? `${usernames[0]} is unblocked`
      : `${plural(done, "user", "users")} unblocked`,
    "info",
    {
      ms: UNBLOCK_UNDO_MS,
      action: lifted.length
        ? {
            label: "Undo",
            run: () =>
              void (async () => {
                for (const { username, again } of lifted) {
                  const o = await block(username, again);
                  if (!o.ok) toast(`${username}: ${o.error}`, "error");
                }
              })()
          }
        : undefined
    }
  );
};

/** Unblocks `username` in one click; the toast offers to undo it for a few seconds */
export const unblock = (username: string) => unblockMany([username]);

/** Unblocks `username` when `blocked`, else opens the block dialog for them */
export const toggleBlock = (username: string, blocked: boolean) => {
  if (blocked) void unblock(username);
  else blocking.ask(username);
};
