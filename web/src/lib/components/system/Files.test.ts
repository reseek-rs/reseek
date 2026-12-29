import { goto } from "$app/navigation";
import { mount, unmount } from "svelte";
import { afterEach, describe, expect, it, vi } from "vitest";

import { app } from "#lib/app.svelte.js";
import { confirmation } from "#lib/feedback/confirm.svelte.js";
import { session } from "#lib/session.svelte.js";
import type { Root } from "#lib/system/localfiles.js";
import { flush } from "#lib/testing/flush.js";
import { active, press, ticked } from "#lib/testing/keys.js";
import { fakeNetwork } from "#lib/testing/network.js";
import { box } from "#lib/testing/state.svelte.js";

import Files from "./Files.svelte";

vi.mock("$app/navigation", () => ({ goto: vi.fn() }));

/** Answers the screen's reads of the analysis reports and queue with none, and the rest by `listing` */
const withoutAnalyses = (listing: (url: URL) => unknown) => (url: URL) => {
  if (url.pathname.endsWith("/analysis")) return { items: [], total: 0 };
  if (url.pathname.endsWith("/analysis/queue")) return { jobs: [], backlog: 0 };
  return listing(url);
};

/** The props of the explorer at the address `query`, which takes no move */
const at = (query = "") => ({ query: new URLSearchParams(query), onquery: () => {} });

describe("the file explorer", () => {
  let component: ReturnType<typeof mount> | null = null;
  afterEach(() => {
    if (component) unmount(component);
    component = null;
    session.principal = null;
    app.options = null;
    confirmation.open = false;
    vi.unstubAllGlobals();
    document.body.innerHTML = "";
  });

  it("walks the listing by key, opens a directory with Enter and deletes the selection", async () => {
    session.principal = { name: "me", role: "readWrite" } as never;
    app.options = { remote_file_management: true } as never;
    fakeNetwork(
      withoutAnalyses(() => ({
        name: "Album",
        relativePath: "",
        directories: [{ name: "CD1", relativePath: "CD1", modifiedAt: "2026-10-26T10:00:00Z" }],
        files: [
          { name: "a.flac", relativePath: "a.flac", size: 3, modifiedAt: "2026-10-26T10:00:00Z" },
          { name: "b.flac", relativePath: "b.flac", size: 3, modifiedAt: "2026-10-26T10:00:00Z" }
        ]
      }))
    );
    component = mount(Files, {
      target: document.body,
      props: { root: "downloads", path: "Album", ...at() }
    });
    await flush();
    const grid = document.querySelector("[role=treegrid]")!;
    press(grid, "ArrowDown");
    expect(active(grid)).toBe("..");
    press(grid, "ArrowDown");
    press(grid, "Enter");
    expect(goto).toHaveBeenCalledWith("#/system/files?root=downloads&path=Album%2FCD1");
    press(grid, "ArrowDown");
    press(grid, " ", { shiftKey: true });
    press(grid, "ArrowDown");
    press(grid, " ", { shiftKey: true });
    expect(ticked()).toEqual(["f:Album/a.flac", "f:Album/b.flac"]);
    press(grid, "Delete");
    expect(confirmation.question?.title).toBe("Delete 2 items?");
  });

  it("opens a folder in place, reading it, and closes it with the keys", async () => {
    const listings: Record<string, unknown> = {
      "Album": {
        name: "Album",
        relativePath: "",
        directories: [{ name: "CD1", relativePath: "CD1", modifiedAt: "2026-10-26T10:00:00Z" }],
        files: []
      },
      "Album/CD1": {
        name: "CD1",
        relativePath: "",
        directories: [{ name: "Scans", relativePath: "Scans", modifiedAt: "2026-10-26T10:00:00Z" }],
        files: [
          { name: "1.flac", relativePath: "1.flac", size: 3, modifiedAt: "2026-10-26T10:00:00Z" }
        ]
      },
      "Album/CD1/Scans": {
        name: "Scans",
        relativePath: "",
        directories: [],
        files: [
          { name: "a.jpg", relativePath: "a.jpg", size: 3, modifiedAt: "2026-10-26T10:00:00Z" }
        ]
      }
    };
    const net = fakeNetwork(
      withoutAnalyses((url) => {
        const encoded = url.pathname.split("/directories/")[1];
        const path = new TextDecoder().decode(
          Uint8Array.from(atob(encoded.replaceAll("-", "+").replaceAll("_", "/")), (c) =>
            c.charCodeAt(0)
          )
        );
        return listings[path];
      })
    );
    component = mount(Files, {
      target: document.body,
      props: { root: "downloads", path: "Album", ...at() }
    });
    await flush();
    const grid = document.querySelector("[role=treegrid]")!;
    const rows = () =>
      [...grid.querySelectorAll("[role=row][data-line]")].map((r) => r.getAttribute("data-line"));
    expect(rows()).toEqual(["..", "folder:Album/CD1"]);
    press(grid, "ArrowDown");
    press(grid, "ArrowDown");
    press(grid, "ArrowRight");
    await flush();
    const cd1 = ["folder:Album/CD1", "f:Album/CD1/1.flac", "folder:Album/CD1/Scans"];
    expect(rows()).toEqual(["..", ...cd1]);
    // every row has its cells, and a folder its level and whether it is open
    for (const row of grid.querySelectorAll("[role=row][data-line]")) {
      expect(row.querySelector("[role=gridcell]")).not.toBeNull();
    }
    const folder = grid.querySelector('[data-line="folder:Album/CD1"]')!;
    expect([folder.getAttribute("aria-level"), folder.getAttribute("aria-expanded")]).toEqual([
      "1",
      "true"
    ]);
    expect(grid.querySelector('[data-line="f:Album/CD1/1.flac"]')!.getAttribute("aria-level")).toBe(
      "2"
    );
    // one listing per folder: the open folder, then the one opened in place
    expect(net.requests.filter((r) => r.url.pathname.includes("/directories/"))).toHaveLength(2);
    press(grid, "ArrowLeft");
    expect(rows()).toEqual(["..", "folder:Album/CD1"]);
    // with Ctrl, every folder inside opens too; the list hands it the chord
    press(grid, "ArrowRight", { ctrlKey: true });
    await flush();
    expect(rows()).toEqual([
      "..",
      "folder:Album/CD1",
      "f:Album/CD1/1.flac",
      "folder:Album/CD1/Scans",
      "f:Album/CD1/Scans/a.jpg"
    ]);
  });

  it("shows the root it was moved to when the last one answers late", async () => {
    let answerDownloads!: () => void;
    fakeNetwork(
      withoutAnalyses((url) => {
        const listing = (file: string) => ({
          name: "",
          relativePath: "",
          directories: [],
          files: [{ name: file, relativePath: file, size: 3, modifiedAt: "2026-10-26T10:00:00Z" }]
        });
        if (url.pathname.includes("/files/incomplete/")) return listing("partial.flac");
        return new Promise((resolve) => (answerDownloads = () => resolve(listing("done.flac"))));
      })
    );
    const shown = box<Root>("downloads");
    component = mount(Files, {
      target: document.body,
      props: {
        get root() {
          return shown.value;
        },
        path: "",
        ...at()
      }
    });
    await flush();
    shown.value = "incomplete";
    await flush();
    answerDownloads();
    await flush();
    const rows = [...document.querySelectorAll("[role=row][data-line]")];
    expect(rows.map((r) => r.getAttribute("data-line"))).toEqual(["f:partial.flac"]);
  });

  it("keeps its sort when the screen is left and opened again", async () => {
    fakeNetwork(
      withoutAnalyses(() => ({
        name: "",
        relativePath: "",
        directories: [],
        files: ["a.flac", "b.flac"].map((name) => ({
          name,
          relativePath: name,
          length: 3,
          modifiedAt: "2026-10-26T10:00:00Z"
        }))
      }))
    );
    const open = async () => {
      component = mount(Files, {
        target: document.body,
        props: { root: "downloads", path: "", ...at() }
      });
      await flush();
    };
    const rows = () =>
      [...document.querySelectorAll("[role=row][data-line]")].map((r) =>
        r.getAttribute("data-line")
      );
    await open();
    expect(rows()).toEqual(["f:a.flac", "f:b.flac"]);
    [...document.querySelectorAll("[role=columnheader] button")]
      .find((b) => b.textContent?.trim() === "Name")!
      .dispatchEvent(new MouseEvent("click", { bubbles: true }));
    await flush();
    expect(rows()).toEqual(["f:b.flac", "f:a.flac"]);

    unmount(component!);
    await open();
    expect(rows()).toEqual(["f:b.flac", "f:a.flac"]);
  });

  it("reads its analysis filter from the address and clears it there, keeping the folder", async () => {
    fakeNetwork(
      withoutAnalyses(() => ({
        name: "Album",
        relativePath: "",
        directories: [],
        files: [
          { name: "a.flac", relativePath: "a.flac", size: 3, modifiedAt: "2026-10-26T10:00:00Z" }
        ]
      }))
    );
    const query = box(new URLSearchParams("root=downloads&path=Album&show=fake"));
    component = mount(Files, {
      target: document.body,
      props: {
        root: "downloads",
        path: "Album",
        get query() {
          return query.value;
        },
        onquery: (next: URLSearchParams) => (query.value = next)
      }
    });
    await flush();
    const files = () =>
      [...document.querySelectorAll("[role=row][data-line]")]
        .map((r) => r.getAttribute("data-line"))
        .filter((l) => l?.startsWith("f:"));
    expect(files()).toEqual([]);

    document.querySelector<HTMLButtonElement>('[aria-label="Remove filter Marked fake"]')!.click();
    await flush();
    expect(query.value.toString()).toBe("root=downloads&path=Album");
    expect(files()).toEqual(["f:Album/a.flac"]);
  });
});
