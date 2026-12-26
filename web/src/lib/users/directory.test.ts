import { describe, expect, it } from "vitest";

import { readAddress, writeAddress } from "#lib/lists/address.svelte.js";

import { DIRECTORY_FIELDS } from "./directory";

describe("the directory's address", () => {
  it("spells its filters as the links to it do", () => {
    const at = {
      ...readAddress(new URLSearchParams("tab=all&page=4"), DIRECTORY_FIELDS),
      q: "ann",
      blocked: true,
      presence: "Online" as const,
      hasTransfers: true
    };
    const written = writeAddress(new URLSearchParams("tab=all&page=4"), DIRECTORY_FIELDS, at);
    expect(written.toString()).toBe("tab=all&page=4&q=ann&blocked=1&presence=Online&has=transfers");
    expect(readAddress(written, DIRECTORY_FIELDS)).toEqual(at);
  });
});
