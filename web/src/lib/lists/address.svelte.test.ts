import { flushSync } from "svelte";
import { afterEach, describe, expect, it } from "vitest";

import {
  choiceField,
  flagField,
  ListAddress,
  listField,
  readAddress,
  textField,
  writeAddress
} from "./address.svelte";

describe("a list's address", () => {
  const fields = {
    q: textField("q"),
    blocked: flagField("blocked"),
    hasTransfers: flagField("has", "transfers"),
    presence: choiceField("presence", ["Online", "Away"] as const),
    types: listField("type")
  };

  it("reads back every filter it writes, keeping what is not its own", () => {
    const at = {
      ...readAddress(new URLSearchParams("tab=all"), fields),
      q: "ann",
      hasTransfers: true,
      presence: "Online" as const,
      types: ["a", "b"],
      page: 3
    };
    const written = writeAddress(new URLSearchParams("tab=all"), fields, at);
    expect(written.toString()).toBe(
      "tab=all&page=3&q=ann&has=transfers&presence=Online&type=a%2Cb"
    );
    expect(readAddress(written, fields)).toEqual(at);
  });

  it("leaves out each filter turned off, and reads what a link leaves out as off", () => {
    const query = new URLSearchParams("q=x&blocked=1&presence=Away&type=a&page=2");
    const at = readAddress(query, fields);
    const off = { ...at, q: " ", blocked: false, presence: "" as const, types: [], page: 1 };
    expect(writeAddress(query, fields, off).toString()).toBe("");
    expect(readAddress(new URLSearchParams("presence=Gone"), fields)).toEqual({
      q: "",
      blocked: false,
      hasTransfers: false,
      presence: "",
      types: [],
      page: 1,
      size: 50
    });
  });

  it("reads a value a link names twice once", () => {
    expect(readAddress(new URLSearchParams("type=a,b,a"), fields).types).toEqual(["a", "b"]);
  });
});

describe("a list kept in its address", () => {
  const fields = { q: textField("q"), types: listField("type", ["a", "b", "c"] as const) };
  let stop: (() => void) | null = null;
  afterEach(() => {
    stop?.();
    stop = null;
  });

  /** the list at `query`, whose writes the test hands back to it when it says */
  const start = (query: string) => {
    const shown = $state({ query: new URLSearchParams(query) });
    const written: URLSearchParams[] = [];
    let list!: ListAddress<typeof fields>;
    stop = $effect.root(() => {
      list = new ListAddress(
        fields,
        () => shown.query,
        (next) => written.push(next)
      );
    });
    flushSync();
    const giveBack = (at: number) => {
      shown.query = written[at];
      flushSync();
    };
    return { list, shown, written, giveBack };
  };

  it("keeps every filter cleared one after another before the address answers", () => {
    const { list, written, giveBack } = start("q=x&type=a,b&page=3");
    list.filter({ types: list.at.types.filter((t) => t !== "a") });
    list.filter({ types: list.at.types.filter((t) => t !== "b") });
    list.filter({ q: "" });
    expect(written.at(-1)!.toString()).toBe("");
    giveBack(0);
    expect(list.at).toMatchObject({ q: "", types: [], page: 1 });
    giveBack(2);
    expect(list.at).toMatchObject({ q: "", types: [], page: 1 });
  });

  it("keeps a value the address gives back equal to the one shown", () => {
    const { list, shown, giveBack } = start("q=x&type=a,b");
    const types = list.at.types;
    list.filter({ q: "y" });
    giveBack(0);
    expect(list.at.types).toBe(types);
    shown.query = new URLSearchParams("q=y&type=a,b");
    flushSync();
    expect(list.at.types).toBe(types);
    shown.query = new URLSearchParams("q=y&type=a");
    flushSync();
    expect(list.at.types).toEqual(["a"]);
  });

  it("follows a link that moves the address", () => {
    const { list, shown } = start("q=x");
    list.filter({ q: "y" });
    shown.query = new URLSearchParams("type=c");
    flushSync();
    expect(list.at).toMatchObject({ q: "", types: ["c"] });
  });
});
