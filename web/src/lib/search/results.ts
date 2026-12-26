import type { Schemas } from "#lib/api/client.js";
import { withKnownAttributes } from "#lib/files/attributes.js";
import { filterResponse, type Filters } from "#lib/files/filters.js";
import { HIDE_DEFAULTS, LONG_QUEUE, type ResultSort } from "#lib/settings.svelte.js";

export type SearchResponse = Schemas["SearchResponse"];
export type SearchFile = Schemas["File"];

/** One response with the key its card is rendered by */
export type Result = { key: string; response: SearchResponse };

/**
 * A response as the page keeps it, every file's figures that can't be true unknown, so the files
 * show, sort and filter as files without them
 */
export const readResponse = (response: SearchResponse): SearchResponse => ({
  ...response,
  files: response.files.map(withKnownAttributes),
  lockedFiles: response.lockedFiles.map(withKnownAttributes)
});

/**
 * Keys responses in the order they came: the username, after how many responses that user gave
 * before. A search takes one response from each user; the count keeps keys unique should a
 * stored list ever hold two. The streamed responses and the stored ones come in the same order,
 * so a card keeps its key when the stored list replaces the streamed one
 */
export class ResultKeys {
  #seen = new Map<string, number>();

  next(response: SearchResponse): Result {
    const n = this.#seen.get(response.username) ?? 0;
    this.#seen.set(response.username, n + 1);
    return { key: `${n}:${response.username}`, response };
  }

  /** Whether a response from `username` was keyed */
  has(username: string) {
    return this.#seen.has(username);
  }
}

/** A toggle that hides results */
export type HideKey = keyof typeof HIDE_DEFAULTS;

/**
 * The toggles that hide results, each with its chip's name beside the others under "Hide", its
 * name alone in the line of filters on, and what its chip says on hover
 */
export const HIDING: { key: HideKey; chip: string; label: string; hint?: string }[] = [
  { key: "hideLocked", chip: "Locked files", label: "Locked files hidden" },
  { key: "hideNoFreeSlots", chip: "No free slot", label: "Users with no free slot hidden" },
  {
    key: "hideOffline",
    chip: "Offline users",
    label: "Offline users hidden",
    hint: "Users who were offline when last checked"
  },
  {
    key: "hideLongQueues",
    chip: `Queues over ${LONG_QUEUE}`,
    label: `Queues over ${LONG_QUEUE} hidden`
  }
];

export type ResultOptions = {
  /** users whose cards were dismissed, and users who are blocked unless shown */
  hidden: (username: string) => boolean;
  filters: Filters;
  hideLocked: boolean;
  hideNoFreeSlots: boolean;
  /** users the directory last saw offline */
  offline?: (username: string) => boolean;
  /** the longest queue a user may have and stay; none when null */
  maxQueue?: number | null;
  /** null keeps the order the responses came in, while a search still runs */
  sort: ResultSort | null;
};

/** Where a queue sorts: one the user doesn't say sorts as the longest */
export const queueOrder = (queue: number | null | undefined): number =>
  queue ?? Number.MAX_SAFE_INTEGER;

/**
 * The results as the page shows them: hidden users dropped, locked files emptied when they are
 * hidden, the filter applied, responses left without files dropped, responses without a free
 * slot, from users seen offline or with a long queue dropped when asked, then sorted, ties in the
 * order they came
 */
export const pipeline = (results: Result[], options: ResultOptions): Result[] => {
  const shown: Result[] = [];
  for (const { key, response } of results) {
    if (options.hidden(response.username)) continue;
    const unlocked = options.hideLocked
      ? { ...response, lockedFiles: [], lockedFileCount: 0 }
      : response;
    const filtered = filterResponse(options.filters, unlocked);
    if (filtered.fileCount + filtered.lockedFileCount === 0) continue;
    if (options.hideNoFreeSlots && !filtered.hasFreeUploadSlot) continue;
    if (options.offline?.(response.username)) continue;
    // a queue the user doesn't say is not too long, as a figure a filter can't read passes it
    const queue = filtered.queueLength;
    if (options.maxQueue !== null && options.maxQueue !== undefined && queue != null) {
      if (queue > options.maxQueue) continue;
    }
    shown.push({ key, response: filtered });
  }
  if (options.sort === "uploadSpeed") {
    shown.sort((a, b) => b.response.uploadSpeed - a.response.uploadSpeed);
  } else if (options.sort === "queueLength") {
    shown.sort((a, b) => queueOrder(a.response.queueLength) - queueOrder(b.response.queueLength));
  }
  return shown;
};

export type ResultFile = SearchFile & { locked: boolean };

/** A response's files and then its locked ones, marked; a file listed twice is one file */
export const resultFiles = (response: SearchResponse): ResultFile[] => {
  const seen = new Set<string>();
  const files: ResultFile[] = [];
  const add = (file: SearchFile, locked: boolean) => {
    if (seen.has(file.filename)) return;
    seen.add(file.filename);
    files.push({ ...file, locked });
  };
  for (const file of response.files) add(file, false);
  for (const file of response.lockedFiles) add(file, true);
  return files;
};
