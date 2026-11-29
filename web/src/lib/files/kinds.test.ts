import { describe, expect, it } from "vitest";

import { audioType, needsWav } from "./kinds";

describe("file kinds", () => {
  it("play AIFF as a WAV, and an .m4a only when an analysis found ALAC in it", () => {
    expect([needsWav("a.AIFF"), audioType("a.aiff")]).toEqual([true, "audio/wav"]);
    expect([needsWav("a.m4a", "aac"), needsWav("a.m4a", "alac")]).toEqual([false, true]);
    expect(audioType("a.m4a", "alac")).toBe("audio/wav");
  });
});
