import { describe, expect, it } from "vitest";

import { route } from "#lib/nav.js";

import { analysisHref, parseTarget } from "./address";
import type { Target } from "./analysis";

/** The file a link restores, as the screen reads it from its address */
const restored = (link: string) => {
  const { path, query } = route({ hash: link });
  return { path, file: parseTarget(query.get("file")) };
};

describe("the spectrogram screen's address", () => {
  it("restores the file, whatever a path or a name holds", () => {
    const file: Target = { kind: "file", root: "downloads", path: "Album: Live?/01 & 02 #1.flac" };
    const download: Target = { kind: "download", username: "a:b c", id: "2f1ac000-0000" };
    expect(restored(analysisHref(file))).toEqual({ path: "/analysis", file });
    expect(restored(analysisHref(download))).toEqual({ path: "/analysis", file: download });
  });

  it("reads anything else as no file", () => {
    for (const text of ["", "downloads:", "download:id", "download::bob", "download:id:", "x"]) {
      expect(parseTarget(text)).toBeNull();
    }
    expect(parseTarget("temporary:id/a.flac")).toBeNull();
    expect(parseTarget(null)).toBeNull();
  });
});
