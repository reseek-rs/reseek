import { describe, expect, it } from "vitest";

import type { Schemas } from "#lib/api/client.js";
import { parseFilters } from "#lib/files/filters.js";

import { pipeline, type Result, ResultKeys } from "./results";
import { resultTrees } from "./tree";

const file = (filename: string, size: number): Schemas["File"] => ({
  filename,
  size,
  code: 1,
  isLocked: false,
  attributeCount: 0,
  attributes: [],
  extension: "",
  bitRate: null,
  bitDepth: null,
  durationSeconds: null,
  sampleRate: null,
  isVariableBitRate: null
});

const response = (username: string, n: number): Schemas["SearchResponse"] => {
  const files = [
    file(`@@${username}\\Music\\Album ${n}\\1.flac`, 10 + n),
    file(`@@${username}\\Music\\Album ${n}\\2.mp3`, 20 + n),
    file(`@@${username}\\Music\\Other\\CD${n % 3}\\3.flac`, 30),
    file(`loose ${n}.mp3`, 5)
  ];
  const lockedFiles = n % 2 ? [file(`@@${username}\\Private\\${n}.flac`, 40)] : [];
  return {
    username,
    country: null,
    token: 1,
    hasFreeUploadSlot: true,
    uploadSpeed: 1000 - n,
    queueLength: n,
    fileCount: files.length,
    files,
    lockedFileCount: lockedFiles.length,
    lockedFiles
  };
};

const keys = new ResultKeys();
const results: Result[] = Array.from({ length: 12 }, (_, n) => keys.next(response(`user${n}`, n)));

const shown = (count: number, text = "", sort: "uploadSpeed" | null = null) =>
  pipeline(results.slice(0, count), {
    hidden: () => false,
    filters: parseFilters(text),
    hideLocked: false,
    hideNoFreeSlots: false,
    sort
  });

describe("the results' trees", () => {
  it.each([[[12]], [[1, 2, 3, 12]], [[5, 6, 12]], [[0, 4, 8, 11, 12]]])(
    "are the same taken in flushes of %j as built at once",
    (flushes) => {
      const trees = resultTrees();
      const streamed = flushes.map((count) => trees(shown(count))).at(-1);
      expect(streamed).toEqual(resultTrees()(shown(12)));
    }
  );

  it("keep the tree of a response a flush leaves as it was, and build one a filter changed", () => {
    const trees = resultTrees();
    const [first] = trees(shown(3));
    const flushed = trees(shown(6));
    expect(flushed[0]).toBe(first);
    expect(flushed).toEqual(resultTrees()(shown(6)));

    const filtered = trees(shown(6, "flac"));
    expect(filtered[0]).not.toBe(first);
    expect(filtered).toEqual(resultTrees()(shown(6, "flac")));
    // the stored responses come sorted, each with the files it had
    expect(trees(shown(6, "flac", "uploadSpeed"))).toEqual(
      resultTrees()(shown(6, "flac", "uploadSpeed"))
    );
    expect(trees(shown(6))).toEqual(resultTrees()(shown(6)));
  });
});
