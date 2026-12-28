import { describe, expect, it } from "vitest";

import { countriesIn } from "./countries";

describe("the countries typed for a group", () => {
  it("are read once each, as the codes the country database uses", () => {
    expect(countriesIn(" se, no\nDK,,SE ")).toEqual(["SE", "NO", "DK"]);
    expect(countriesIn("uk")).toEqual(["GB"]);
    expect(countriesIn("")).toEqual([]);
  });

  it("are refused when one is no country", () => {
    expect(countriesIn("SE, Norway")).toEqual({ error: "Norway is not a two-letter country code" });
    expect(countriesIn("SE ZQ")).toEqual({ error: "No country has the code ZQ" });
  });

  it.each(["ZZ", "EU", "EZ", "UN", "QO", "XA", "XB", "IC", "AC"])(
    "are refused for %s, a named region that is no country",
    (code) => {
      expect(countriesIn(code)).toEqual({ error: `No country has the code ${code}` });
    }
  );

  it("can be Kosovo, which has a code outside the standard", () => {
    expect(countriesIn("xk")).toEqual(["XK"]);
  });
});
