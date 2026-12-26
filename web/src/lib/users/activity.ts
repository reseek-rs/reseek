import { api, byUser, type Schemas } from "#lib/api/client.js";
import { dayOf, getFileName, plural } from "#lib/format.js";
import type { Page } from "#lib/lists/paged.svelte.js";
import { call, type Outcome } from "#lib/request.js";
import { endingText, isSucceeded, type Transfer } from "#lib/transfers/states.js";

/** One line of what happened with a user: when, and what */
export type Entry = { key: string; at: string; text: string };

/** The most rows the daemon's paged lists answer one request with */
const MOST = 500;

/**
 * One kind of line, newest first: the newest `wanted` of them at least, or all there are, and how
 * many there are in all
 */
type Source = (wanted: number) => Promise<Outcome<Page<Entry>>>;

type Failure = Extract<Outcome<unknown>, { ok: false }>;

const failed = (outcome: Outcome<unknown>): outcome is Failure => !outcome.ok;

/** A list the daemon pages, read from its start until `wanted` rows or its end */
const pagedSource =
  <T>(
    read: (at: { offset: number; limit: number }) => Promise<Outcome<Page<T>>>,
    entry: (row: T) => Entry
  ): Source =>
  async (wanted) => {
    const items: Entry[] = [];
    let total = 0;
    do {
      const outcome = await read({
        offset: items.length,
        limit: Math.min(MOST, wanted - items.length)
      });
      if (!outcome.ok) return outcome;
      items.push(...outcome.data.items.map(entry));
      total = outcome.data.total;
      if (!outcome.data.items.length) break;
    } while (items.length < Math.min(wanted, total));
    return { ok: true, data: { items, total } };
  };

/** A transfer as one line, at the time it ended, or was asked for while it runs */
const transferEntry = (t: Transfer): Entry => {
  const key = `t:${t.id}`;
  const name = getFileName(t.filename);
  const what = t.direction === "Upload" ? "Upload of" : "Download of";
  if (!t.endedAt) return { key, at: t.requestedAt, text: `${what} ${name} requested` };
  if (isSucceeded(t.state)) {
    const done = t.direction === "Upload" ? "Uploaded" : "Downloaded";
    return { key, at: t.endedAt, text: `${done} ${name}` };
  }
  const outcome = endingText(t.state);
  return {
    key,
    at: t.endedAt,
    text: `${what} ${name} ${outcome}${t.exception ? `: ${t.exception}` : ""}`
  };
};

/**
 * The user's transfers in `state`, newest first by the time their line shows: finished ones by
 * when they ended, the others by when they were asked for
 */
const transfers = (username: string, state: Schemas["TransferStateCategory"]): Source =>
  pagedSource(
    ({ offset, limit }) =>
      call(() =>
        api.GET("/api/v0/users/{username}/transfers", {
          params: {
            path: byUser(username).path,
            query: {
              ...byUser(username).query,
              state,
              sort: state === "Completed" ? "endedAt" : "requestedAt",
              order: "desc",
              offset,
              limit
            }
          }
        })
      ),
    transferEntry
  );

type BlockEvent = Schemas["Page_EventRecord"]["items"][number];

const blockEntry = (e: BlockEvent): Entry => ({
  key: `e:${e.id}`,
  at: e.timestamp,
  text:
    e.type === "UserBlocked"
      ? `Blocked by ${e.data.by}${e.data.reason ? `: ${e.data.reason}` : ""}`
      : e.type === "UserUnblocked"
        ? e.data.reason === "expired"
          ? "Block expired"
          : `Unblocked by ${e.data.by}`
        : e.type
});

/** The user's blocks and unblocks, newest first */
const blocks = (username: string): Source =>
  pagedSource(
    ({ offset, limit }) =>
      call(() =>
        api.GET("/api/v0/events", {
          params: { query: { username, type: "UserBlocked,UserUnblocked", offset, limit } }
        })
      ),
    blockEntry
  );

/**
 * The messages with the user, one line a day, newest first. The conversation is read whole, as
 * the daemon counts messages and not the days they fall on
 */
const messageDays = async (username: string): Promise<Outcome<Page<Entry>>> => {
  const messages: Schemas["PrivateMessage"][] = [];
  let before: number | undefined;
  for (;;) {
    const outcome = await call(() =>
      api.GET("/api/v0/conversations/{username}/messages", {
        params: {
          path: byUser(username).path,
          query: { ...byUser(username).query, before, limit: MOST }
        }
      })
    );
    // a user never messaged has no conversation, which the daemon answers with 404
    if (!outcome.ok && outcome.status === 404) break;
    if (!outcome.ok) return outcome;
    messages.push(...outcome.data);
    if (outcome.data.length < MOST) break;
    before = Math.min(...outcome.data.map((m) => m.localId));
  }
  const days = new Map<string, { at: string; n: number }>();
  for (const m of messages) {
    const day = dayOf(m.timestamp);
    const seen = days.get(day);
    if (!seen) days.set(day, { at: m.timestamp, n: 1 });
    else {
      seen.n += 1;
      if (m.timestamp > seen.at) seen.at = m.timestamp;
    }
  }
  const items = [...days].map(([day, { at, n }]) => ({
    key: `m:${day}`,
    at,
    text: plural(n, "message", "messages")
  }));
  return { ok: true, data: { items: items.sort(newestFirst), total: items.length } };
};

/** Newest first, ties by key, so a line keeps its place from one read of a page to the next */
const newestFirst = (a: Entry, b: Entry) =>
  Date.parse(b.at) - Date.parse(a.at) || (a.key < b.key ? -1 : a.key > b.key ? 1 : 0);

/**
 * Reads pages of what happened with one user, newest first: transfers, messages by day, blocks.
 * The daemon keeps each kind apart, so the first `offset + limit` of each are read and merged,
 * which holds the page whichever kinds it is made of. The day lines need the whole conversation,
 * so they are read once and kept for the next pages, until a read of them fails. A read that
 * fails fails the page, as the others alone would place lines on the wrong page
 */
export const activityReader = () => {
  let days: { username: string; read: Promise<Outcome<Page<Entry>>> } | undefined;
  return async (
    username: string,
    { offset, limit }: { offset: number; limit: number }
  ): Promise<Outcome<Page<Entry>>> => {
    if (days?.username !== username) days = { username, read: messageDays(username) };
    const held = days;
    const sources = [
      transfers(username, "Completed"),
      transfers(username, "Queued"),
      transfers(username, "InProgress"),
      blocks(username)
    ];
    const read = await Promise.all([held.read, ...sources.map((source) => source(offset + limit))]);
    if (failed(read[0]) && days === held) days = undefined;
    const failure = read.find(failed);
    if (failure) return failure;
    const pages = read.flatMap((outcome) => (outcome.ok ? [outcome.data] : []));
    return {
      ok: true,
      data: {
        items: pages
          .flatMap((p) => p.items)
          .sort(newestFirst)
          .slice(offset, offset + limit),
        total: pages.reduce((sum, p) => sum + p.total, 0)
      }
    };
  };
};
