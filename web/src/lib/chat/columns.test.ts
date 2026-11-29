import { describe, expect, it } from "vitest";

import { column } from "./columns.svelte";

const LIMITS = { min: 15, width: 18, max: 28 };
const REM = 16;

describe("column", () => {
  it("gives way to the room left, never under its least", () => {
    const narrow = column(LIMITS, 400, 260, REM);
    expect(narrow.width).toBe(260);
    expect(narrow.max).toBe(260);
    expect(narrow.initial).toBe(260);
    expect(column(LIMITS, 400, 100, REM)).toMatchObject({ width: 240, max: 240, initial: 240 });
  });
});
