import { api, byUser, type Schemas } from "#lib/api/client.js";
import { getFileName, plural } from "#lib/format.js";
import type { Page } from "#lib/lists/paged.svelte.js";
import { call, type Outcome } from "#lib/request.js";
import { shownZone } from "#lib/timezone.js";
import { endingText, isEnded, isSucceeded } from "#lib/transfers/states.js";

/** One line of what happened with a user: when, and what */
export type Entry = { key: string; at: string; text: string };

type Line = Schemas["UserActivity"];

/** What a line says, and the key it keeps from one read to the next */
const told = (line: Line): Omit<Entry, "at"> => {
  switch (line.kind) {
    case "transfer": {
      const key = `t:${line.id}`;
      const name = getFileName(line.filename);
      const what = line.direction === "upload" ? "Upload of" : "Download of";
      if (!isEnded(line.state)) return { key, text: `${what} ${name} requested` };
      if (isSucceeded(line.state)) {
        const done = line.direction === "upload" ? "Uploaded" : "Downloaded";
        return { key, text: `${done} ${name}` };
      }
      const why = line.exception ? `: ${line.exception}` : "";
      return { key, text: `${what} ${name} ${endingText(line.state)}${why}` };
    }
    case "messages":
      return { key: `m:${line.day}`, text: plural(line.count, "message", "messages") };
    case "blocked":
      return {
        key: `e:${line.id}`,
        text: `Blocked by ${line.by}${line.reason ? `: ${line.reason}` : ""}`
      };
    case "unblocked":
      return {
        key: `e:${line.id}`,
        text: line.reason === "expired" ? "Block expired" : `Unblocked by ${line.by}`
      };
  }
};

/**
 * Reads pages of what happened with one user, newest first, as the daemon merges them. Each page
 * read leaves the cursor its end is read on from, so the page after it costs the daemon that
 * page alone, and a jump is counted from the nearest page before it that was read
 */
export const activityReader = () => {
  /** the cursor that reads on from each offset a page ended at, for one user's days in one zone */
  let held: { of: string; cursors: Map<number, string> } | undefined;
  return async (
    username: string,
    { offset, limit }: { offset: number; limit: number }
  ): Promise<Outcome<Page<Entry>>> => {
    const timeZone = shownZone() ?? new Intl.DateTimeFormat().resolvedOptions().timeZone;
    const of = JSON.stringify([username, timeZone]);
    if (held?.of !== of) held = { of, cursors: new Map() };
    const { cursors } = held;
    const from = Math.max(0, ...[...cursors.keys()].filter((at) => at <= offset));
    const outcome = await call(() =>
      api.GET("/api/v0/users/{username}/activity", {
        params: {
          path: byUser(username).path,
          query: {
            ...byUser(username).query,
            cursor: cursors.get(from),
            offset: offset - from,
            limit,
            timeZone
          }
        }
      })
    );
    if (!outcome.ok) return outcome;
    const { items, total, next } = outcome.data;
    // the cursors past this page are of reads before it, whose entries may have moved since
    for (const at of cursors.keys()) if (at > offset) cursors.delete(at);
    if (next) cursors.set(offset + items.length, next);
    return {
      ok: true,
      data: { items: items.map((line) => ({ at: line.at, ...told(line) })), total }
    };
  };
};
