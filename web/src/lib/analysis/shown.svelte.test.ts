import { goto } from "$app/navigation";
import { flushSync } from "svelte";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import type { Target } from "./analysis";
import { shown } from "./shown.svelte";

const at = vi.hoisted(() => ({
  page: { url: new URL("http://localhost/#/downloads"), state: {} as App.PageState },
  navigating: { to: null as { url: URL } | null }
}));

vi.mock("$app/navigation", () => ({ goto: vi.fn() }));
vi.mock("$app/state", () => at);

const show = (address: string) => (at.page.url = new URL(`http://localhost/${address}`));
const file = (path: string): Target => ({ kind: "file", root: "downloads", path });

describe("the file the spectrogram screen shows", () => {
  beforeEach(() => {
    show("#/downloads");
    at.page.state = {};
    shown.file = null;
    vi.mocked(goto).mockClear();
  });
  afterEach(() => {
    at.navigating.to = null;
    vi.restoreAllMocks();
  });

  it("opens a file as a step Back returns from, once however often it is pressed", () => {
    shown.open(file("one.flac"), "one.flac");
    expect(goto).toHaveBeenCalledExactlyOnceWith("#/analysis?file=downloads%3Aone.flac", {
      state: { fromList: true },
      persistState: true
    });
    at.navigating.to = { url: new URL(`http://localhost/${vi.mocked(goto).mock.calls[0][0]}`) };
    shown.open(file("one.flac"), "one.flac");
    expect(goto).toHaveBeenCalledOnce();
  });

  it("goes back to the list it was opened from, else to the one the file is listed in", () => {
    const back = vi.spyOn(history, "back").mockImplementation(() => {});
    show("#/analysis?file=downloads%3Aone.flac");
    at.page.state = { fromList: true };
    shown.back();
    expect(back).toHaveBeenCalledOnce();
    expect(goto).not.toHaveBeenCalled();

    at.page.state = {};
    shown.file = { target: file("one.flac"), name: null };
    shown.back();
    expect(goto).toHaveBeenLastCalledWith("#/system/files");
    shown.file = { target: { kind: "download", username: "bob", id: "1" }, name: null };
    shown.back();
    expect(goto).toHaveBeenLastCalledWith("#/downloads");
  });

  it("follows the address and keeps the name a list gave", () => {
    const address = $state({ query: new URLSearchParams("file=downloads:one.flac") });
    shown.file = { target: file("one.flac"), name: "One" };
    const stop = $effect.root(() => {
      $effect(() => shown.follow(address.query));
    });
    flushSync();
    expect(shown.file).toEqual({ target: file("one.flac"), name: "One" });
    address.query = new URLSearchParams("file=downloads:two.flac");
    flushSync();
    expect(shown.file).toEqual({ target: file("two.flac"), name: null });
    address.query = new URLSearchParams();
    flushSync();
    expect(shown.file).toBeNull();
    stop();
  });
});
