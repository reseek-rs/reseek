import { flushSync, mount, unmount } from "svelte";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import InspectorPane from "#lib/components/inspector/InspectorPane.svelte";
import { FILTER_SETTLE_MS } from "#lib/components/ui/filter/filter.js";
import TooltipHost from "#lib/components/ui/TooltipHost.svelte";
import { toasts } from "#lib/feedback/toast.svelte.js";
import { UNDO_MS } from "#lib/feedback/undo.js";
import { inspectorPrefs, SETTLE_MS } from "#lib/inspector/inspector.svelte.js";
import { remember } from "#lib/lists/scroll.svelte.js";
import { live } from "#lib/live/live.svelte.js";
import { session } from "#lib/session.svelte.js";
import { transfer } from "#lib/testing/fixtures.js";
import { flushFaked } from "#lib/testing/flush.js";
import { focusByKeys, press, ticked } from "#lib/testing/keys.js";
import { connected } from "#lib/testing/live.js";
import { box } from "#lib/testing/state.svelte.js";
import { hovered } from "#lib/testing/tooltip.js";
import { defaults, views } from "#lib/transfers/grid/settings.svelte.js";
import type { Transfer } from "#lib/transfers/states.js";
import { downloads } from "#lib/transfers/transfers.svelte.js";

import TransfersPage from "./TransfersPage.svelte";

vi.mock("$app/state", () => ({ page: { url: new URL("http://localhost/#/downloads") } }));
vi.mock("$app/navigation", () => ({ goto: vi.fn() }));

/** the grouped listing the daemon answers, one directory per transfer */
const grouped = (rows: Transfer[]) =>
  rows.map((t) => ({
    username: t.username,
    directories: [{ directory: "d", fileCount: 1, files: [t] }]
  }));

describe("the transfers table", () => {
  let component: ReturnType<typeof mount> | null = null;
  let hostPane: ReturnType<typeof mount> | null = null;
  let listing: Transfer[] = [];
  // a test that fakes the scroll height puts it back here, which runs even when it times out
  const scrollHeight = Object.getOwnPropertyDescriptor(Element.prototype, "scrollHeight")!;

  beforeEach(() => {
    vi.useFakeTimers();
    Object.assign(views.download, defaults("download"), { layout: "list" });
  });
  afterEach(() => {
    Object.defineProperty(Element.prototype, "scrollHeight", scrollHeight);
    remember("transfers.download", null);
    session.principal = null;
    if (component) unmount(component);
    if (hostPane) unmount(hostPane);
    component = hostPane = null;
    inspectorPrefs.open = false;
    live.stop();
    downloads.clear();
    toasts.splice(0);
    vi.useRealTimers();
    vi.unstubAllGlobals();
    document.body.innerHTML = "";
  });

  /** the address, which what is written into it comes back from as the route does */
  let address = box(new URLSearchParams());
  /** the page's props at the address `at` */
  const props = (direction: "download" | "upload", at = "") => {
    address = box(new URLSearchParams(at));
    return {
      direction,
      get query() {
        return address.value;
      },
      onquery: (next: URLSearchParams) => (address.value = next)
    };
  };

  /** mounts the downloads at the address `at`, and the inspector's pane unless `pane` is false */
  const start = async (at = "", pane = true) => {
    const net = connected((url) =>
      url.pathname.endsWith("/api/v0/transfers/downloads") ? grouped(listing) : undefined
    );
    component = mount(TransfersPage, { target: document.body, props: props("download", at) });
    if (pane) hostPane = mount(InspectorPane, { target: document.body });
    await flushFaked();
    await flushFaked();
    return net;
  };
  const row = (id: string) =>
    document.querySelector(`[role=rowgroup] [role=row][data-line="${id}"]`);
  const order = () =>
    [...document.querySelectorAll("[role=rowgroup] [role=row]")]
      .toSorted(
        (a, b) =>
          parseFloat((a as HTMLElement).style.top) - parseFloat((b as HTMLElement).style.top)
      )
      .map((r) => r.getAttribute("data-line"));

  const grid = () => document.querySelector("[role=treegrid]")!;
  const signIn = () =>
    (session.principal = {
      name: "a",
      role: "Administrator",
      session: null
    } as unknown as typeof session.principal);
  const pane = () => document.querySelector('aside[aria-label="Details"]');
  /** Lets the inspector's waits run out and its answers come back */
  const settle = async () => {
    await vi.advanceTimersByTimeAsync(SETTLE_MS);
    flushSync();
  };

  it("patches a row in place by frame and by reconcile, and holds the order while frozen", async () => {
    const a = transfer({ filename: "x\\b.flac" });
    const b = transfer({ filename: "x\\c.flac" });
    listing = [a, b];
    const net = await start();
    expect(order()).toEqual([a.id, b.id]);
    const first = row(a.id)!;
    const name = first.querySelector("button")!;

    const selection = document.getSelection()!;
    selection.setBaseAndExtent(row(a.id)!, 0, row(b.id)!, row(b.id)!.childNodes.length);
    // the patched cells change their text, so what stays is where the selection starts and ends
    const held = () => {
      const now = document.getSelection()!;
      expect(now.isCollapsed).toBe(false);
      expect(now.anchorNode).toBe(row(a.id));
      expect(now.focusNode).toBe(row(b.id));
    };

    // a frame patches one row
    net.frame("transfers.updated", { ...a, state: "InProgress", percentComplete: 40 });
    await flushFaked();
    expect(row(a.id)).toBe(first);
    expect(first.querySelector("button")).toBe(name);
    expect(first.textContent).toContain("40%");
    held();

    // a reconcile with a new row: the old rows keep their nodes
    const c = transfer({ filename: "x\\d.flac" });
    listing = [{ ...a, state: "InProgress", percentComplete: 55 }, b, c];
    await downloads.load();
    await flushFaked();
    expect(row(a.id)).toBe(first);
    expect(first.textContent).toContain("55%");
    expect(order()).toEqual([a.id, b.id, c.id]);
    held();

    // while the user holds the table, a row that sorts first waits at the end
    const release = downloads.list.freeze.hold();
    const early = transfer({ filename: "x\\a.flac" });
    net.frame("transfers.added", early);
    await flushFaked();
    expect(order()).toEqual([a.id, b.id, c.id, early.id]);
    expect(row(a.id)).toBe(first);
    release();
    await flushFaked();
    // the selection inside the table holds it still too
    expect(order()).toEqual([a.id, b.id, c.id, early.id]);
    document.getSelection()!.removeAllRanges();
    await flushFaked();
    expect(order()).toEqual([early.id, a.id, b.id, c.id]);
    expect(row(a.id)).toBe(first);
  });

  it("shows a row's tooltips to a mouse", async () => {
    signIn();
    const a = transfer({ filename: "x\\a.flac", state: "Completed, Succeeded" });
    listing = [a];
    await start();
    const host = mount(TooltipHost, { target: document.body });
    expect(await hovered(() => row(a.id)!.querySelector('[aria-label="Remove"]')!)).toBe("Remove");
    expect(
      await hovered(() =>
        [...row(a.id)!.querySelectorAll("button")].find((b) => b.textContent.startsWith("a.flac"))!
      )
    ).toBe("x\\a.flac");
    unmount(host);
  });

  it("asks why a queued upload waits when the keys come to it", async () => {
    const columns = defaults("upload").columns.map((c) =>
      c.id === "queue" ? { ...c, visible: true } : c
    );
    Object.assign(views.upload, defaults("upload"), { layout: "list", columns });
    const t = transfer({ direction: "Upload", state: "Queued, Locally" });
    const net = connected((url) =>
      url.pathname.endsWith("/api/v0/transfers/uploads") ? grouped([t]) : undefined
    );
    component = mount(TransfersPage, { target: document.body, props: props("upload") });
    await flushFaked();
    await flushFaked();
    const note = row(t.id)!.querySelector<HTMLElement>("[role=note]")!;
    expect(note.getAttribute("tabindex")).toBe("0");
    focusByKeys(note);
    await flushFaked();
    expect(net.requests.some((r) => r.url.pathname.endsWith(`/${t.id}/why`))).toBe(true);
    Object.assign(views.upload, defaults("upload"));
  });

  it("comes back on the row it was left at, where rows arrived above it meanwhile", async () => {
    // jsdom lays out no content, and at a scroll height of 0 a scroll up reads as the browser
    // holding the offset within shorter content, so boxes get content taller than any offset here
    Object.defineProperty(Element.prototype, "scrollHeight", { configurable: true, value: 1e5 });
    const name = (n: number) => `x\\${n + 100}.flac`;
    // the page without the inspector's pane, which this leaves alone, and a few rows past the top
    listing = Array.from({ length: 12 }, (_, n) => transfer({ filename: name(n * 2) }));
    const again = async () => {
      unmount(component!);
      component = null;
      await start("", false);
    };
    await start("", false);
    // a scroll the table did not make itself, which ends any return to where an earlier test
    // left it
    grid().scrollTop = 36 * 6 + 10;
    grid().dispatchEvent(new Event("scroll"));
    await flushFaked();
    const left = grid().scrollTop;

    // three rows that sort before the one at the top came while the screen was away
    listing = [
      ...Array.from({ length: 3 }, (_, n) => transfer({ filename: name(n * 2 + 1) })),
      ...listing
    ];
    await again();
    expect(grid().scrollTop - left).toBe(3 * 36);

    // left at the top, it opens at the top again, over the rows that came meanwhile
    grid().scrollTop = 0;
    grid().dispatchEvent(new Event("scroll"));
    await flushFaked();
    listing = [transfer({ filename: name(-1) }), ...listing];
    await again();
    expect(grid().scrollTop).toBe(0);
  });

  describe("keys", () => {
    const bulk = (net: Awaited<ReturnType<typeof start>>) =>
      net.requests.filter((r) => r.url.pathname.endsWith("/bulk"));
    const focusIn = (target: Element) =>
      target.dispatchEvent(new FocusEvent("focusin", { bubbles: true }));

    it("leave Ctrl, Cmd and Alt shortcuts to the browser on a focused row", async () => {
      signIn();
      const a = transfer({ state: "InProgress", percentComplete: 10 });
      listing = [a];
      const net = await start();
      press(grid(), "ArrowDown");
      for (const mods of [{ ctrlKey: true }, { metaKey: true }, { altKey: true }]) {
        for (const key of ["c", "r", "o"])
          expect(press(grid(), key, mods).defaultPrevented).toBe(false);
      }
      await flushFaked();
      expect(bulk(net)).toEqual([]);

      // the plain key still cancels
      expect(press(grid(), "c").defaultPrevented).toBe(true);
      await flushFaked();
      expect(bulk(net).map((r) => r.body)).toEqual([{ action: "cancel", ids: [a.id] }]);
    });

    it("leave Enter and Space to a focused checkbox and act on its row with the rest", async () => {
      signIn();
      const a = transfer({ filename: "x\\a.flac", state: "Completed, Succeeded" });
      const b = transfer({ filename: "x\\b.flac", state: "Completed, Succeeded" });
      listing = [a, b];
      await start();
      const box = row(a.id)!.querySelector('[role="checkbox"]')!;
      focusIn(box);
      // the checkbox takes both: Enter does nothing, Space ticks its row
      press(box, "Enter");
      await flushFaked();
      expect(pane()).toBeNull();
      press(box, " ");
      expect(ticked()).toEqual([a.id]);

      expect(press(box, "a", { ctrlKey: true }).defaultPrevented).toBe(true);
      expect(ticked()).toEqual([a.id, b.id]);
      expect(press(box, "Delete").defaultPrevented).toBe(true);
      await flushFaked();
      // removed from the screen at once, from the daemon once the undo has passed
      expect(toasts[0].text).toBe("Removed 2 transfers");
      expect([row(a.id), row(b.id)]).toEqual([null, null]);
    });

    it("download a finished download again with r, as its menu does", async () => {
      signIn();
      const a = transfer({ filename: "x\\a.flac", state: "Completed, Succeeded" });
      listing = [a];
      const net = await start();
      press(grid(), "ArrowDown");
      expect(press(grid(), "r").defaultPrevented).toBe(true);
      await flushFaked();
      expect(bulk(net).map((r) => r.body)).toEqual([{ action: "retry", ids: [a.id] }]);
    });

    it("remove the focused row alone when it is outside the selection, and undo it", async () => {
      signIn();
      const a = transfer({ filename: "x\\a.flac", state: "Completed, Succeeded" });
      const b = transfer({ filename: "x\\b.flac", state: "Completed, Succeeded" });
      const c = transfer({ filename: "x\\c.flac", state: "Completed, Succeeded" });
      listing = [a, b, c];
      const net = await start();
      press(grid(), "ArrowDown");
      press(grid(), " ", { shiftKey: true });
      press(grid(), "ArrowDown");
      press(grid(), " ", { shiftKey: true });
      press(grid(), "ArrowDown");
      expect(ticked()).toEqual([a.id, b.id]);
      press(grid(), "Delete");
      await flushFaked();
      expect(row(c.id)).toBeNull();
      expect(row(a.id)).not.toBeNull();
      // Undo brings the row back and nothing is asked of the daemon
      toasts[0].action!.run();
      await vi.advanceTimersByTimeAsync(UNDO_MS);
      flushSync();
      expect(row(c.id)).not.toBeNull();
      expect(bulk(net)).toEqual([]);
    });

    it("select a group from its header with Ctrl+A and Space, and close it with Enter", async () => {
      signIn();
      Object.assign(views.download, { layout: "tree", groupBy: "user" });
      const a = transfer({ username: "alice" });
      const b = transfer({ username: "bob" });
      listing = [a, b];
      const net = await start();
      const header = row("user:bob")!.querySelector('[role="checkbox"]')!;
      focusIn(header);
      expect(press(header, "a", { metaKey: true }).defaultPrevented).toBe(true);
      expect(ticked()).toEqual([b.id]);
      press(grid(), " ");
      expect(ticked()).toEqual([]);
      press(grid(), " ");
      expect(ticked()).toEqual([b.id]);
      for (const key of ["Delete", "r", "c", "o"]) {
        expect(press(grid(), key).defaultPrevented).toBe(false);
      }
      await flushFaked();
      expect(bulk(net)).toEqual([]);
      expect(pane()).toBeNull();
      // a header is a folder line: Enter closes its group
      press(grid(), "Enter");
      expect(row(b.id)).toBeNull();
    });

    it("show a group header's tooltips to a mouse", async () => {
      signIn();
      Object.assign(views.download, { layout: "tree", groupBy: "user" });
      listing = [transfer({ username: "alice", state: "Completed, Succeeded" })];
      await start();
      const host = mount(TooltipHost, { target: document.body });
      const header = row("user:alice")!.querySelector("[role=rowheader]")!;
      expect(await hovered(() => header.querySelector('[aria-label="Remove group"]')!)).toBe(
        "Remove group"
      );
      unmount(host);
    });

    it("name a job's users as usernames in its header", async () => {
      Object.assign(views.download, { layout: "tree", groupBy: "job" });
      listing = [
        transfer({ username: "alice", jobId: "J1" }),
        transfer({ username: "bob", jobId: "J1" })
      ];
      await start();
      const header = row("job:J1")!;
      expect(header.textContent.replace(/\s+/g, " ")).toContain("Downloads from alice and bob");
      const names = [...header.querySelectorAll("a")].map((a) => a.textContent);
      expect(names).toEqual(["alice", "bob"]);
    });

    it("select only the group's transfers still listed", async () => {
      const a = transfer({ filename: "x\\a.flac" });
      const b = transfer({ filename: "x\\b.mp3" });
      listing = [a, b];
      Object.assign(views.download, { layout: "tree", groupBy: "user" });
      await start();
      row(a.id)!.dispatchEvent(new PointerEvent("pointerdown", { bubbles: true }));
      const filter = document.querySelector<HTMLInputElement>(
        'input[aria-label="Filter downloads"]'
      )!;
      filter.value = "ext:flac";
      filter.dispatchEvent(new Event("input", { bubbles: true }));
      await vi.advanceTimersByTimeAsync(FILTER_SETTLE_MS);
      flushSync();
      expect(row(b.id)).toBeNull();
      press(grid(), "a", { ctrlKey: true });
      expect(ticked()).toEqual([a.id]);
      expect(document.body.textContent).toContain("1 selected");
    });

    it("act on the row last clicked", async () => {
      const a = transfer({ filename: "x\\a.flac" });
      const b = transfer({ filename: "x\\b.flac" });
      listing = [a, b];
      await start();
      press(grid(), "ArrowDown");
      row(b.id)!.dispatchEvent(new PointerEvent("pointerdown", { bubbles: true }));
      press(grid(), " ", { shiftKey: true });
      expect(ticked()).toEqual([b.id]);
      const active = grid().getAttribute("aria-activedescendant")!;
      expect(document.getElementById(active)?.getAttribute("data-line")).toBe(b.id);
    });

    it("move past a folded group to the next row", async () => {
      Object.assign(views.download, { layout: "tree", groupBy: "user" });
      const a = transfer({ username: "alice" });
      const b = transfer({ username: "bob" });
      const c = transfer({ username: "carol" });
      listing = [a, b, c];
      await start();
      const fold = row("user:bob")!.querySelector('button[aria-label="Close bob"]')!;
      fold.dispatchEvent(new PointerEvent("pointerdown", { bubbles: true }));
      (fold as HTMLButtonElement).click();
      flushSync();
      expect(row(b.id)).toBeNull();
      // carol's header, then her row
      press(grid(), "ArrowDown");
      press(grid(), "ArrowDown");
      press(grid(), " ", { shiftKey: true });
      expect(ticked()).toEqual([c.id]);
      // her header, bob's folded one, then alice's row
      press(grid(), "ArrowUp");
      press(grid(), "ArrowUp");
      press(grid(), "ArrowUp");
      press(grid(), " ", { shiftKey: true });
      expect(ticked().toSorted()).toEqual([a.id, c.id].toSorted());
    });

    it("keep focus on a row control while its row is drawn, and on the table once it is not", async () => {
      listing = Array.from({ length: 80 }, (_, n) =>
        transfer({ filename: `x\\${String(n).padStart(2, "0")}.flac` })
      );
      await start();
      const scrollTo = (top: number) => {
        Object.defineProperty(grid(), "scrollTop", { value: top, configurable: true });
        grid().dispatchEvent(new Event("scroll"));
        flushSync();
      };
      const box = row(listing[5].id)!.querySelector<HTMLElement>('[role="checkbox"]')!;
      box.focus();
      // three rows down, the sixth row is still drawn
      scrollTo(36 * 3);
      expect(document.activeElement).toBe(box);
      scrollTo(2000);
      expect(document.activeElement).toBe(grid());
      expect(grid().getAttribute("aria-activedescendant")).toBeNull();
    });

    it("give focus to the table when a confirm closes onto a control that left", async () => {
      signIn();
      Object.assign(views.download, { layout: "tree", groupBy: "user" });
      const a = transfer({ filename: "x\\a.flac", state: "InProgress", percentComplete: 5 });
      const b = transfer({ filename: "x\\b.flac", state: "InProgress", percentComplete: 5 });
      const other = transfer({ username: "bob", filename: "y\\c.flac" });
      listing = [a, b, other];
      const net = await start();
      const cancelGroup = row("user:alice")!.querySelector<HTMLButtonElement>(
        'button[aria-label="Cancel group"]'
      )!;
      cancelGroup.focus();
      // a group with running transfers asks before it is canceled
      cancelGroup.click();
      await flushFaked();
      expect(document.body.textContent).toContain("Cancel 2 active transfers?");
      const dismiss = [...document.querySelectorAll("button")].find(
        (x) => x.textContent === "Cancel"
      )!;
      for (const t of [a, b]) {
        net.frame("transfers.removed", { id: t.id, username: t.username, direction: "Download" });
      }
      await flushFaked();
      dismiss.click();
      await vi.advanceTimersByTimeAsync(500);
      flushSync();
      expect(document.activeElement).toBe(grid());
    });

    it("select a group from the pinned header after scrolling", async () => {
      Object.assign(views.download, { layout: "tree", groupBy: "user" });
      listing = Array.from({ length: 30 }, (_, n) =>
        transfer({
          username: n < 25 ? "alice" : "bob",
          filename: `x\\${String(n).padStart(2, "0")}.flac`
        })
      );
      await start();
      Object.defineProperty(grid(), "scrollTop", { value: 36 * 5, configurable: true });
      grid().dispatchEvent(new Event("scroll"));
      flushSync();
      const pinned = document.querySelector(
        '[data-pinned][data-line="user:alice"] [role="checkbox"]'
      )!;
      pinned.dispatchEvent(new PointerEvent("pointerdown", { bubbles: true }));
      press(pinned, "a", { ctrlKey: true });
      expect(ticked().length).toBeGreaterThan(0);
      expect(document.body.textContent).toContain("25 selected");
    });

    it("hold the table under a card or a menu opened from the pinned header", async () => {
      Object.assign(views.download, { layout: "tree", groupBy: "user" });
      listing = Array.from({ length: 30 }, (_, n) =>
        transfer({ username: "alice", filename: `x\\${String(n).padStart(2, "0")}.flac` })
      );
      await start();
      // held five rows down, whatever the table asks of it later
      Object.defineProperty(grid(), "scrollTop", {
        get: () => 36 * 5,
        set: () => {},
        configurable: true
      });
      grid().dispatchEvent(new Event("scroll"));
      flushSync();
      const pinned = () =>
        document.querySelector<HTMLElement>('[data-pinned][data-line="user:alice"]')!;
      // the name's card, from the keys
      press(pinned().querySelector("a")!, " ");
      await flushFaked();
      expect(
        document.querySelector('[role="dialog"][aria-label="Profile of alice"]')
      ).not.toBeNull();
      expect(downloads.list.freeze.frozen).toBe(true);
      press(document.querySelector('[role="dialog"]')!, "Escape");
      await flushFaked();
      expect(downloads.list.freeze.frozen).toBe(false);
      // the header's menu, from a right-click
      const at = { bubbles: true, cancelable: true, clientX: 5, clientY: 5 };
      pinned().querySelector("[role=rowheader]")!.dispatchEvent(new MouseEvent("contextmenu", at));
      await flushFaked();
      expect(document.querySelector("[role=menu]")).not.toBeNull();
      expect(downloads.list.freeze.frozen).toBe(true);
    });

    it("offer at a right-click what a row's More offers, and on a user's header the group's", async () => {
      signIn();
      Object.assign(views.download, { layout: "tree", groupBy: "user" });
      const a = transfer({
        username: "alice",
        filename: "x\\a.flac",
        state: "Completed, Succeeded"
      });
      listing = [a];
      await start();
      const items = () =>
        [...document.querySelectorAll("[role=menu] [role^=menuitem]")].map((i) =>
          i.textContent.trim()
        );
      const closed = async () => {
        press(document.querySelector("[role=menuitem]")!, "Escape");
        await vi.waitFor(() => expect(document.querySelector("[role=menu]")).toBeNull());
      };
      row(a.id)!.querySelector<HTMLElement>('[aria-label="More for a.flac"]')!.click();
      await flushFaked();
      const offered = items();
      expect(offered).toContain("Remove");
      await closed();

      const at = { bubbles: true, cancelable: true, clientX: 5, clientY: 5 };
      row(a.id)!.querySelector("[role=gridcell]")!.dispatchEvent(new MouseEvent("contextmenu", at));
      await flushFaked();
      expect(items()).toEqual(offered);
      await closed();

      row("user:alice")!
        .querySelector("[role=rowheader]")!
        .dispatchEvent(new MouseEvent("contextmenu", at));
      await flushFaked();
      expect(items()).toContain("Remove group");
    });

    it("show no transfer in the inspector once the filter takes it out of the table", async () => {
      const a = transfer({ filename: "x\\a.flac" });
      listing = [a];
      await start();
      press(grid(), "ArrowDown");
      press(grid(), "i");
      expect(pane()?.querySelector("h2")?.textContent).toBe("a.flac");
      const filter = document.querySelector<HTMLInputElement>(
        'input[aria-label="Filter downloads"]'
      )!;
      filter.value = "nothing matches";
      filter.dispatchEvent(new Event("input", { bubbles: true }));
      await vi.advanceTimersByTimeAsync(FILTER_SETTLE_MS);
      flushSync();
      expect(row(a.id)).toBeNull();
      expect(pane()?.querySelector("h2")).toBeNull();
      expect(pane()?.textContent).toContain("No file selected");
    });

    it("give focus back to the table when the inspector closes from inside", async () => {
      const a = transfer();
      listing = [a];
      await start();
      press(grid(), "ArrowDown");
      press(grid(), "i");
      const close = pane()!.querySelector<HTMLButtonElement>('[aria-label="Close details"]')!;
      close.focus();
      close.click();
      await vi.runOnlyPendingTimersAsync();
      flushSync();
      expect(pane()).toBeNull();
      expect(document.activeElement).toBe(grid());
    });

    it("leave the keys in the table after an action in the inspector", async () => {
      vi.stubGlobal("open", vi.fn());
      const done = { state: "Completed, Succeeded", localPath: "/downloads/x" } as const;
      const a = transfer({ filename: "x\\a.flac", ...done });
      const b = transfer({ filename: "x\\b.flac", ...done });
      listing = [a, b];
      await start();
      press(grid(), "ArrowDown");
      press(grid(), "i");
      expect(pane()?.querySelector("h2")?.textContent).toBe("a.flac");
      const open = [...pane()!.querySelectorAll("button")].find(
        (b) => b.textContent.trim() === "Open"
      )!;
      // a press that keeps its default would move focus to the button
      const down = new MouseEvent("mousedown", { bubbles: true, cancelable: true });
      open.dispatchEvent(down);
      expect(down.defaultPrevented).toBe(true);
      open.click();
      await flushFaked();
      press(grid(), "ArrowDown");
      await settle();
      expect(pane()?.querySelector("h2")?.textContent).toBe("b.flac");
    });

    it("give focus to the pane when its menu removes the last transfer", async () => {
      const a = transfer();
      listing = [a];
      await start();
      signIn();
      press(grid(), "ArrowDown");
      press(grid(), "i");
      const more = pane()!.querySelector<HTMLButtonElement>('[aria-label="More actions"]')!;
      more.focus();
      press(more, "Enter");
      await vi.runOnlyPendingTimersAsync();
      flushSync();
      const remove = [...document.querySelectorAll<HTMLElement>("[role=menuitem]")].find((i) =>
        i.textContent?.includes("Remove")
      )!;
      remove.focus();
      press(remove, "Enter");
      // short of the Undo's countdown, which would carry the removal out
      await vi.advanceTimersByTimeAsync(100);
      flushSync();
      expect(pane()?.textContent).toContain("No file selected");
      expect(document.activeElement).toBe(pane());
    });

    it("leave the docked inspector open on Escape, a menu taking it first", async () => {
      const a = transfer();
      listing = [a];
      await start();
      press(grid(), "ArrowDown");
      press(grid(), " ", { shiftKey: true });
      press(grid(), "Enter");
      expect(pane()).not.toBeNull();

      const menu = document.createElement("div");
      menu.setAttribute("role", "menu");
      document.body.append(menu);
      press(grid(), "Escape");
      expect(ticked()).toEqual([a.id]);
      menu.remove();

      press(grid(), "Escape");
      expect(ticked()).toEqual([]);
      expect(pane()).not.toBeNull();
    });
  });

  it("asks for a transfer's history again when it moves to a new state", async () => {
    const a = transfer({ state: "Queued, Remotely" });
    listing = [a];
    const net = await start();
    press(grid(), "ArrowDown");
    press(grid(), "Enter");
    await settle();
    const asks = () =>
      net.requests.filter((r) => r.url.searchParams.get("includeHistory") === "true").length;
    expect(asks()).toBe(1);
    net.frame("transfers.updated", { ...a, percentComplete: 0 });
    await settle();
    expect(asks()).toBe(1);
    net.frame("transfers.updated", { ...a, state: "InProgress" });
    await settle();
    expect(asks()).toBe(2);
  });

  it("asks about the file focus rests on, not those it passes", async () => {
    const files = ["a", "b", "c"].map((n) => transfer({ filename: `x\\${n}.flac` }));
    listing = files;
    const net = await start();
    press(grid(), "ArrowDown");
    press(grid(), "Enter");
    const histories = () =>
      net.requests.filter((r) => r.url.searchParams.get("includeHistory") === "true");
    // the file the inspector opened on is asked about at once
    await vi.advanceTimersByTimeAsync(0);
    expect(histories().map((r) => r.url.pathname.split("/").at(-1))).toEqual([files[0].id]);
    press(grid(), "ArrowDown");
    await vi.advanceTimersByTimeAsync(SETTLE_MS / 2);
    press(grid(), "ArrowDown");
    await settle();
    expect(histories().map((r) => r.url.pathname.split("/").at(-1))).toEqual([
      files[0].id,
      files[2].id
    ]);
  });
  it("shows one download job's files when the Jobs page links to it", async () => {
    listing = [
      transfer({ id: "a", jobId: "J1" }),
      transfer({ id: "b", jobId: "J2", filename: "@@a\\Music\\Album\\02 Two.flac" })
    ];
    await start("job=J1");
    expect(row("a")).not.toBeNull();
    expect(row("b")).toBeNull();
    expect(document.body.textContent).toContain("One download job");
    // the link points once: it leaves the address, and the chip holds the filter
    expect(address.value.toString()).toBe("");
    document
      .querySelector<HTMLButtonElement>('[aria-label="Remove filter One download job"]')!
      .click();
    await flushFaked();
    expect(row("b")).not.toBeNull();
  });

  /** The options of the State filter's menu, opened */
  const stateOptions = async () => {
    [...document.querySelectorAll<HTMLButtonElement>("button[aria-haspopup=menu]")]
      .find((b) => b.textContent.trim().startsWith("State"))!
      .click();
    await flushFaked();
    return [...document.querySelectorAll<HTMLElement>("[role=menuitemcheckbox]")];
  };

  it("filters by the states its address names, and writes one picked into it", async () => {
    const moving = transfer({ id: "a", state: "InProgress" });
    const waiting = transfer({ id: "b", state: "Queued, Remotely" });
    listing = [moving, waiting];
    await start("state=queued");
    expect(row("a")).toBeNull();
    expect(row("b")).not.toBeNull();
    const options = await stateOptions();
    expect(
      options.filter((o) => o.ariaChecked === "true").map((o) => o.textContent.trim())
    ).toEqual([expect.stringMatching(/^Queued/)]);
    options.find((o) => o.textContent.trim().startsWith("Active"))!.click();
    await flushFaked();
    expect(address.value.get("state")).toBe("queued,active");
    expect(row("a")).not.toBeNull();
  });

  it("counts no row that is gone while the held list still shows it", async () => {
    const a = transfer({ filename: "x\\b.flac" });
    const b = transfer({ filename: "x\\c.flac" });
    listing = [a, b];
    const net = await start();
    await stateOptions();
    const queued = () =>
      [...document.querySelectorAll("[role=menuitemcheckbox]")]
        .map((option) => option.textContent.replace(/\s+/g, ""))
        .find((text) => text.startsWith("Queued"));
    expect(queued()).toBe("Queued2");
    const release = downloads.list.freeze.hold();
    net.frame("transfers.removed", { id: a.id, username: a.username, direction: "Download" });
    await flushFaked();
    expect(row(a.id)).not.toBeNull();
    expect(queued()).toBe("Queued1");
    release();
    await flushFaked();
    expect(row(a.id)).toBeNull();
    expect(queued()).toBe("Queued1");
  });
});
