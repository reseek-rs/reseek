import { describe, expect, it } from "vitest";

import { SELECTION_MOST, withSelection } from "./virtual.svelte";

const run = (from: number, to: number) => Array.from({ length: to - from + 1 }, (_, i) => from + i);

describe("the lines a text selection keeps drawn", () => {
  const view = { startIndex: 40, endIndex: 50 };

  it("are every line from the selection's ends to the view", () => {
    expect(withSelection(run(38, 52), view, [])).toEqual(run(38, 52));
    // a drag that started on line 10 and scrolled down
    expect(withSelection(run(38, 52), view, [10, 49])).toEqual(run(10, 52));
    // the view scrolled away from a selection above it
    expect(withSelection(run(38, 52), view, [10, 12])).toEqual(run(10, 52));
    expect(withSelection(run(38, 52), view, [45, 90])).toEqual(run(38, 90));
  });

  it("stop a fixed way past the view", () => {
    const far = { startIndex: 2000, endIndex: 2010 };
    expect(withSelection(run(1998, 2012), far, [3, 2005])).toEqual(
      run(2000 - SELECTION_MOST, 2012)
    );
  });
});
