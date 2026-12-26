import { afterEach, describe, expect, it } from "vitest";

import { chatTime, exactTime, sameDay, shortTime } from "./format";
import { settings } from "./settings.svelte";
import { serverZone, serverZoneFrom } from "./timezone";

describe("the time zone instants are shown in", () => {
  afterEach(() => {
    settings.timeZone = "browser";
    serverZoneFrom(() => null);
  });

  const AT = "2026-03-14T23:05:01Z";

  it("is UTC or the daemon's when chosen, for every way an instant is written", () => {
    settings.timeZone = "utc";
    expect(exactTime(AT)).toContain("11:05:01");
    expect(exactTime(AT)).toContain("UTC");
    expect(sameDay(AT, "2026-03-14T00:00:00Z")).toBe(true);

    serverZoneFrom(() => "Asia/Tokyo");
    settings.timeZone = "server";
    // 08:05 on the 15th in Tokyo
    expect(shortTime(AT)).toContain("08:05");
    expect(sameDay(AT, "2026-03-14T00:00:00Z")).toBe(false);
    expect(chatTime(AT, Date.parse("2026-03-15T03:00:00Z"))).toBe(shortTime(AT));
  });

  it("stays the browser's when the daemon names what is no zone", () => {
    settings.timeZone = "browser";
    const own = shortTime(AT);
    serverZoneFrom(() => "Not/AZone");
    settings.timeZone = "server";
    expect(serverZone()).toBeNull();
    expect(shortTime(AT)).toBe(own);
  });
});
