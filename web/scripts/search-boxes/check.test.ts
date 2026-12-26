import { describe, expect, it } from "vitest";

import { searchBoxFaults } from "./check.ts";

const SCREEN = "src/lib/components/jobs/JobsPage.svelte";
const faults = (markup: string, file = SCREEN) =>
  searchBoxFaults(file, `<script lang="ts">\n${IMPORTS}\n</script>\n${markup}`).length;
const IMPORTS = [
  'import Input from "#lib/components/ui/Input.svelte";',
  'import * as Suggest from "#lib/components/ui/suggest/suggest.js";',
  'import Field from "#lib/components/Field.svelte";'
].join("\n");

describe("the search box check", () => {
  it("finds a search box however its type is written", () => {
    expect(faults(`<input type="search" />`)).toBe(1);
    expect(faults(`<Input type={wide ? "search" : "text"} />`)).toBe(1);
    expect(faults(`<input {...{ type: "search" }} />`)).toBe(1);
    expect(faults(`<svelte:element this={"input"} type="search" />`)).toBe(1);
    expect(faults(`<Field type="search" />`)).toBe(1);
    expect(faults(`<input type="SEARCH" />`)).toBe(1);
    expect(faults(`<Input type={"Search"} />`)).toBe(1);
    expect(searchBoxFaults("src/lib/x.ts", `box.type = "search";`)).toHaveLength(1);
    expect(searchBoxFaults("src/lib/x.ts", `box.setAttribute("TYPE", "Search");`)).toHaveLength(1);
  });

  it("finds an input whose type it cannot read", () => {
    expect(faults(`<input type={kind} />`)).toBe(1);
    expect(faults(`<Input {...props} />`)).toBe(1);
    expect(faults(`<input {type} />`)).toBe(1);
    expect(faults(`<svelte:element this="input" {type} />`)).toBe(1);
    expect(faults(`<input {@attach (n) => { n.type = kind; }} />`)).toBe(1);
    expect(searchBoxFaults("src/lib/x.ts", `box.setAttribute("type", kind);`)).toHaveLength(1);
  });

  it("leaves the kit, the suggest boxes and other inputs alone", () => {
    expect(faults(`<Suggest.Box type="search" first={null} onchoose={pick} />`)).toBe(0);
    expect(faults(`<input type={shown ? "text" : "password"} {...{ id: "x" }} />`)).toBe(0);
    expect(faults(`<svelte:element this={href ? "a" : "button"} {type} {...rest} />`)).toBe(0);
    expect(
      searchBoxFaults("src/lib/x.ts", `box.type = "text";\nif (e.type === kind) go();`)
    ).toEqual([]);
    expect(faults(`<input type="search" />`, "src/lib/components/ui/filter/Text.svelte")).toBe(0);
    expect(faults(`<Input {...rest} />`, "src/lib/components/ui/suggest/Box.svelte")).toBe(0);
  });
});
