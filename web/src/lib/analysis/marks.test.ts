import { describe, expect, it } from "vitest";

import { chipOf, type Mark, passes } from "./marks";

const reading: Mark = {
  verdict: "likely_transcode",
  profile: "MP3 ~128 kbps",
  judgment: null,
  note: null,
  stale: false
};
const fake: Mark = { ...reading, judgment: "fake", note: "an old rip" };

describe("filtering files by their analysis", () => {
  it("tells marked, analyzed and not analyzed files apart", () => {
    expect(passes("fake", fake, true)).toBe(true);
    expect(passes("fake", reading, true)).toBe(false);
    expect(passes("genuine", { ...reading, judgment: "legit" }, true)).toBe(true);
    expect(passes("analyzed", reading, true)).toBe(true);
    expect(passes("analyzed", undefined, true)).toBe(false);
    expect(passes("unanalyzed", undefined, true)).toBe(true);
    // a cover image is not waiting to be analyzed
    expect(passes("unanalyzed", undefined, false)).toBe(false);
  });

  it("goes by the analyzer's reading even when the user judged the file", () => {
    expect(passes("reading:likely_transcode", fake, true)).toBe(true);
    expect(passes("reading:consistent", fake, true)).toBe(false);
    expect(passes("reading:consistent", undefined, true)).toBe(false);
  });

  it("finds no reading in a report an older version made", () => {
    const stale = { ...reading, stale: true };
    expect(passes("reading:likely_transcode", stale, true)).toBe(false);
    expect(passes("analyzed", stale, true)).toBe(true);
  });
});

describe("a file's chip", () => {
  it("names the reading, the user's judgment over it, and no reading for an old report", () => {
    expect(chipOf(reading)).toEqual({ label: "Transcode", tone: "danger" });
    expect(chipOf(fake)).toEqual({ label: "Fake", tone: "danger" });
    expect(chipOf({ ...reading, judgment: "legit", stale: true }).label).toBe("Genuine");
    expect(chipOf({ ...reading, stale: true }).label).toBe("Analyzed");
  });
});
