import { describe, expect, it } from "vitest";

import { matcher } from "./match";

describe("a plain filter box", () => {
  it("keeps a row holding every word, in any field and any case", () => {
    const matches = matcher("  Jazz  ann ");
    expect(matches("ann", "Late jazz")).toBe(true);
    expect(matches("ann", "late rock")).toBe(false);
    expect(matches(null, "JAZZ by Ann")).toBe(true);
  });

  it("keeps no word spread across two fields", () => {
    expect(matcher("ab")("a", "b")).toBe(false);
  });

  it("keeps every row while empty", () => {
    expect(matcher(" ")("anything")).toBe(true);
    expect(matcher("")()).toBe(true);
  });
});
