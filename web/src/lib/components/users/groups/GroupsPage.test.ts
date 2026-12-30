import { flushSync, mount, unmount } from "svelte";
import { afterEach, describe, expect, it, vi } from "vitest";

import type { Schemas } from "#lib/api/client.js";
import { app } from "#lib/app.svelte.js";
import type { ConfigView } from "#lib/config/fields.js";
import fixture from "#lib/config/fixtures/view.json";
import { toasts } from "#lib/feedback/toast.svelte.js";
import { live } from "#lib/live/live.svelte.js";
import { session } from "#lib/session.svelte.js";
import { userSummary, written } from "#lib/testing/fixtures.js";
import { flush } from "#lib/testing/flush.js";
import { fakeNetwork } from "#lib/testing/network.js";

import GroupsPage from "./GroupsPage.svelte";

/** The groups of the page as they go, two of them put between those of the default configuration */
const NAMES = ["privileged", "buddies", "jazz", "rock", "leechers", "default"];

/** The options with those groups, jazz above rock, and `jazz` added to what jazz sets */
const view = (jazz: object = {}): ConfigView => {
  const v = structuredClone(fixture) as unknown as ConfigView;
  const { transfers } = v.values as {
    transfers: { group_order: string[]; groups: Record<string, unknown> };
  };
  transfers.group_order = NAMES.filter((name) => name !== "default");
  transfers.groups = {
    ...transfers.groups,
    jazz: { color: "blue", ...jazz },
    rock: { color: "red" }
  };
  return v;
};

const RULES: Record<string, Schemas["GroupRule"][]> = {
  privileged: ["privileged"],
  buddies: ["buddies"],
  leechers: ["sharesFewerThan"]
};

const group = (name: string): Schemas["GroupSummary"] => ({
  name,
  rules: RULES[name] ?? [],
  defined: true,
  members: 0,
  shares: [],
  color: null,
  uploadSettings: false,
  blockedFrom: []
});

/** The profile as `username` of jazz is sent it */
const previewOf = (username: string) => ({
  username,
  group: "jazz",
  blocked: false,
  countryCode: null,
  description: `hi ${username}`,
  pictureUrl: null,
  uploadSlots: 3,
  freeUploadSlot: false,
  queueLength: 7,
  sources: {
    description: "jazz",
    picture: null,
    uploadSlots: null,
    freeUploadSlot: null,
    queueLength: null
  }
});

describe("the groups page", () => {
  afterEach(() => {
    live.stop();
    session.principal = null;
    app.options = null;
    toasts.splice(0);
    vi.unstubAllGlobals();
    document.body.innerHTML = "";
  });

  /**
   * The page as an administrator sees it, with `jazz` added to what jazz sets and `summary` to
   * what the list says of it
   */
  const start = async (jazz: object = {}, summary: Partial<Schemas["GroupSummary"]> = {}) => {
    session.principal = { name: "me", role: "administrator" } as never;
    const net = fakeNetwork((url, method) => {
      if (url.pathname.endsWith("/options/view")) return view(jazz);
      if (url.pathname.endsWith("/groups")) {
        return {
          groups: NAMES.map((n) => (n === "jazz" ? { ...group(n), ...summary } : group(n)))
        };
      }
      if (url.pathname.endsWith("/shares")) return {};
      if (method === "PATCH")
        return { applied: [], restartRequired: [], reconnectRequired: [], revision: "x" };
      return undefined;
    });
    const component = mount(GroupsPage, { target: document.body });
    await flush();
    await flush();
    return { net, component };
  };
  const button = (label: string, within: ParentNode = document) =>
    [...within.querySelectorAll<HTMLButtonElement>("button")].find(
      (b) => b.getAttribute("aria-label") === label || b.textContent?.trim() === label
    )!;
  /** The group editor's Save, which the page's own forms have one of too */
  const save = () => button("Save", document.querySelector('[role="dialog"]')!);

  const typeIn = (box: HTMLInputElement | HTMLTextAreaElement, text: string) => {
    box.value = text;
    box.dispatchEvent(new Event("input", { bubbles: true }));
    flushSync();
  };
  /** Picks `choice` of the setting named `label` in what the group's members see */
  const pick = (label: string, choice: string) => {
    const group = document.querySelector(`[role="radiogroup"][aria-label="${label}"]`)!;
    const item = [...group.querySelectorAll<HTMLButtonElement>("button")].find(
      (b) => b.textContent?.trim() === choice
    );
    item?.click();
    flushSync();
    return !!item;
  };

  it("saves what a group's members see, then uploads the picture picked", async () => {
    vi.stubGlobal(
      "URL",
      Object.assign(URL, { createObjectURL: () => "blob:picked", revokeObjectURL: () => {} })
    );
    const { net, component } = await start();
    document
      .querySelector('[data-line="jazz"]')!
      .querySelectorAll<HTMLButtonElement>("button")
      .forEach((b) => b.textContent?.trim() === "Edit" && b.click());
    await flush();
    pick("Profile text", "Custom");
    typeIn(document.querySelector("#answer-description")!, "hi ");
    button("Variables").click();
    flushSync();
    button("Insert user").click();
    await flush();
    pick("Profile picture", "Custom");
    const file = new File([new Uint8Array([0xff, 0xd8, 0xff])], "me.jpg", { type: "image/jpeg" });
    const input = document.querySelector<HTMLInputElement>('input[type="file"]')!;
    Object.defineProperty(input, "files", { value: [file], configurable: true });
    input.dispatchEvent(new Event("change", { bubbles: true }));
    pick("Queue length", "Custom");
    typeIn(document.querySelector("#answer-queue_length")!, "12");
    save().click();
    await flush();
    const writes = net.requests.filter((r) => r.method !== "GET");
    expect(writes.map((r) => `${r.method} ${r.url.pathname}`)).toEqual([
      "PATCH /api/v0/options/file",
      "PUT /api/v0/groups/jazz/picture"
    ]);
    expect(writes[0].body).toMatchObject({
      set: {
        "transfers.groups": {
          jazz: { answers: { description: "hi {{user}}", queue_length: 12 } }
        }
      }
    });
    await unmount(component);
  });

  describe("who is in a group, in its editor", () => {
    /** The page with alice in jazz by hand, bob in rock, and buddies in the group of their name */
    const openMembers = async () => {
      session.principal = { name: "me", role: "administrator" } as never;
      app.state = { user: { username: "me" } } as never;
      const inGroups = (username: string, groups: string[]) =>
        userSummary(username, {
          groups: groups.map((name) => ({
            name,
            rules: ["manual"],
            defined: true,
            uploadSettings: false,
            color: null,
            blockedFrom: []
          }))
        });
      const directory = [inGroups("alice", ["jazz", "rock"]), inGroups("bob", ["rock"])];
      const net = fakeNetwork((url, method) => {
        const { pathname, searchParams } = url;
        if (pathname.endsWith("/options/view")) return view();
        if (pathname.endsWith("/users")) {
          const group = searchParams.get("group");
          const items = directory.filter((u) => !group || u.groups.some((g) => g.name === group));
          return { items, total: items.length };
        }
        if (pathname.endsWith("/profile"))
          return directory.find((u) => pathname.includes(`/${u.username}/`));
        if (pathname.endsWith("/groups") && method === "GET") return { groups: NAMES.map(group) };
        if (pathname.endsWith("/shares")) return {};
        if (method === "PATCH") return written();
        return method === "PUT" ? {} : undefined;
      });
      const component = mount(GroupsPage, { target: document.body });
      await flush();
      await flush();
      button("Edit", document.querySelector('[data-line="jazz"]')!).click();
      await flush();
      return { net, component };
    };
    const field = (id: string) => document.querySelector<HTMLInputElement>(`#group-${id}`)!;
    afterEach(() => {
      app.state = null;
    });

    it("saves every rule to the option the settings save", async () => {
      const { net, component } = await openMembers();
      field("buddies").click();
      field("privileged").click();
      typeIn(field("files"), "500");
      typeIn(field("directories"), "20");
      typeIn(field("countries"), "se no");
      save().click();
      await flush();
      const patches = net.requests.filter((r) => r.method === "PATCH");
      expect(patches).toHaveLength(1);
      expect(patches[0].body).toMatchObject({
        set: {
          "transfers.groups": {
            jazz: {
              buddies: true,
              privileged: true,
              shares_fewer_than: { files: 500, directories: 20 },
              countries: ["SE", "NO"]
            }
          }
        }
      });
      await unmount(component);
    });

    it("puts users in and takes them out by hand once the group is saved", async () => {
      const { net, component } = await openMembers();
      typeIn(field("user"), "bob");
      await vi.waitFor(() =>
        expect(net.requests.some((r) => r.url.searchParams.get("q") === "bob")).toBe(true)
      );
      await flush();
      field("user").dispatchEvent(new KeyboardEvent("keydown", { key: "Enter", bubbles: true }));
      await flush();
      button("Remove alice").click();
      flushSync();
      const puts = () => net.requests.filter((r) => r.method === "PUT");
      expect(puts()).toEqual([]);
      save().click();
      await vi.waitFor(() => expect(puts()).toHaveLength(2));
      // the other groups each is in by hand stay
      expect(puts().map((r) => [r.url.pathname, r.body])).toEqual([
        ["/api/v0/users/bob/groups", { groups: ["rock", "jazz"] }],
        ["/api/v0/users/alice/groups", { groups: ["rock"] }]
      ]);
      await unmount(component);
    });
  });

  describe("what a group's members are blocked from", () => {
    /** The block box labelled `label` in the editor open */
    const box = (label: string) =>
      [...document.querySelectorAll('[role="dialog"] label')]
        .find((l) => l.textContent?.trim() === label)
        ?.querySelector<HTMLButtonElement>('[role="checkbox"]');
    const edit = async (name: string) => {
      button("Edit", document.querySelector(`[data-line="${name}"]`)!).click();
      await flush();
    };

    it("opens with what the group blocks and saves what is ticked", async () => {
      const { net, component } = await start({ blocked_from: ["messages"] });
      await edit("jazz");
      expect(box("Ignore private messages")?.getAttribute("aria-checked")).toBe("true");
      expect(box("Refuse uploads")?.getAttribute("aria-checked")).toBe("false");
      box("Refuse uploads")!.click();
      flushSync();
      save().click();
      await flush();
      const patches = net.requests.filter((r) => r.method === "PATCH");
      expect(patches).toHaveLength(1);
      expect(patches[0].body).toMatchObject({
        set: { "transfers.groups": { jazz: { blocked_from: ["messages", "uploads"] } } }
      });
      await unmount(component);
    });

    it("says on the group's line what it blocks, and not that it sets nothing", async () => {
      const scopes: Schemas["BlockScope"][] = ["uploads", "searches"];
      const { component } = await start({ blocked_from: scopes }, { blockedFrom: scopes });
      const line = document.querySelector('[data-line="jazz"]')!.textContent;
      expect(line).toContain("Blocks uploads and search results");
      expect(line).not.toContain("Sets nothing");
      await unmount(component);
    });

    it("offers everyone's group nothing to block", async () => {
      const { component } = await start();
      await edit("default");
      expect(box("Refuse uploads")).toBeUndefined();
      await unmount(component);
    });
  });

  // its help says what an empty text means to the option, which the choices say here
  it("gives a custom text no hint to leave it empty", async () => {
    const { component } = await start();
    button("Edit", document.querySelector('[data-line="jazz"]')!).click();
    await flush();
    pick("Limit message", "Custom");
    const setting = document.querySelector("#answer-refusal_reason")!.closest(".grid")!;
    expect([...setting.querySelectorAll("p")].map((p) => p.textContent)).toEqual([]);
    await unmount(component);
  });

  it("previews the profile for the user named, and says which group each value is from", async () => {
    session.principal = { name: "me", role: "readOnly" } as never;
    const net = fakeNetwork((url) => {
      if (url.pathname.endsWith("/groups")) return { groups: [group("buddies")] };
      if (url.pathname.endsWith("/profile/preview/alice")) return previewOf("alice");
      return undefined;
    });
    const component = mount(GroupsPage, { target: document.body });
    await flush();
    const box = document.querySelector<HTMLInputElement>('[aria-label="Preview for user"]')!;
    typeIn(box, "alice");
    box.dispatchEvent(new KeyboardEvent("keydown", { key: "Enter", bubbles: true }));
    await flush();
    expect(net.requests.some((r) => r.url.pathname.endsWith("/profile/preview/alice"))).toBe(true);
    const from = Object.fromEntries(
      [...document.querySelectorAll("dl:last-of-type dt")].map((dt) => [
        dt.textContent?.trim(),
        dt.nextElementSibling?.textContent?.trim()
      ])
    );
    expect(document.body.textContent).toContain("hi alice");
    expect(from).toMatchObject({
      "Profile text": "jazz",
      "Profile picture": "Your profile",
      "Queue length": "Real figure"
    });
    await unmount(component);
  });

  it("shows no other user's profile when the one named can't be loaded", async () => {
    session.principal = { name: "me", role: "readOnly" } as never;
    fakeNetwork((url) => {
      if (url.pathname.endsWith("/groups")) return { groups: [group("buddies")] };
      if (url.pathname.endsWith("/profile/preview/bob"))
        return { status: 500, body: { error: "No answer for bob" } };
      const name = url.pathname.split("/profile/preview/")[1];
      return name ? previewOf(name) : undefined;
    });
    const component = mount(GroupsPage, { target: document.body });
    await flush();
    const box = document.querySelector<HTMLInputElement>('[aria-label="Preview for user"]')!;
    const choose = async (name: string) => {
      typeIn(box, name);
      box.dispatchEvent(new KeyboardEvent("keydown", { key: "Enter", bubbles: true }));
      await flush();
    };
    await choose("alice");
    expect(document.body.textContent).toContain("hi alice");
    await choose("bob");
    expect(document.body.textContent).toContain("No answer for bob");
    expect(document.body.textContent).not.toContain("hi alice");
    expect(document.querySelector('[aria-busy="true"]')).toBeNull();
    await choose("carol");
    expect(document.body.textContent).toContain("hi carol");
    expect(document.body.textContent).not.toContain("No answer for bob");
    await unmount(component);
  });

  it("reads the preview again when the user in it changes, and for no other user", async () => {
    session.principal = { name: "me", role: "readOnly" } as never;
    let description = "hi from jazz";
    const net = fakeNetwork((url) => {
      if (url.pathname.endsWith("/groups")) return { groups: [group("buddies")] };
      if (url.pathname.endsWith("/profile/preview/alice"))
        return { ...previewOf("alice"), description };
      return undefined;
    });
    live.start();
    const component = mount(GroupsPage, { target: document.body });
    await flush();
    const box = document.querySelector<HTMLInputElement>('[aria-label="Preview for user"]')!;
    typeIn(box, "alice");
    box.dispatchEvent(new KeyboardEvent("keydown", { key: "Enter", bubbles: true }));
    await flush();
    const reads = () =>
      net.requests.filter((r) => r.url.pathname.endsWith("/profile/preview/alice")).length;
    expect(reads()).toBe(1);
    description = "hi from rock";
    net.frame("users.updated", userSummary("bob", {}));
    await flush();
    expect(reads()).toBe(1);
    net.frame("users.updated", userSummary("alice", {}));
    await flush();
    expect(reads()).toBe(2);
    expect(document.body.textContent).toContain("hi from rock");
    await unmount(component);
  });

  describe("previewing the profile for groups", () => {
    /** The page with the preview set to groups; `answer` is asked for the preview in given groups */
    const openGroups = async (answer: (groups: string[]) => unknown) => {
      session.principal = { name: "me", role: "readOnly" } as never;
      const daemon = { groups: ["privileged", "jazz", "rock", "default"] };
      const net = fakeNetwork((url) => {
        if (url.pathname.endsWith("/groups")) return { groups: daemon.groups.map((n) => group(n)) };
        if (url.pathname.endsWith("/profile/preview")) return answer(asksOf(url));
        return undefined;
      });
      live.start();
      const component = mount(GroupsPage, { target: document.body });
      await flush();
      const way = document.querySelector('[role="radiogroup"][aria-label="Preview for"]')!;
      button("Groups", way).click();
      await flush();
      const asks = () =>
        net.requests
          .filter((r) => r.url.pathname.endsWith("/profile/preview"))
          .map((r) => asksOf(r.url));
      return { net, component, daemon, asks };
    };
    const asksOf = (url: URL) => url.searchParams.getAll("group");
    const told = (groups: string[]) => ({
      ...previewOf("me"),
      description: `told ${groups.join(" over ") || "everyone"}`
    });
    const toggles = () => [
      ...document.querySelectorAll<HTMLButtonElement>('[role="group"][aria-label="Groups"] button')
    ];
    const press = (label: string) => {
      toggles()
        .find((b) => b.textContent?.trim() === label)!
        .click();
      flushSync();
    };
    /** where the preview says the figure named `label` is from */
    const figureSource = (label: string) =>
      [...document.querySelectorAll("dl:last-of-type dt")]
        .findLast((dt) => dt.textContent?.trim() === label)
        ?.nextElementSibling?.textContent?.trim();
    const busy = () => document.querySelector('[aria-busy="true"]') !== null;

    it("starts from everyone and stacks the groups chosen, highest first", async () => {
      const { component, asks } = await openGroups(told);
      expect(toggles().map((b) => b.textContent?.trim())).toEqual([
        "Blocked users",
        "privileged",
        "jazz",
        "rock"
      ]);
      expect(document.body.textContent).toContain("told everyone");
      press("rock");
      await flush();
      press("jazz");
      await flush();
      expect(asks()).toEqual([[], ["rock"], ["jazz", "rock"]]);
      expect(document.body.textContent).toContain("told jazz over rock");
      press("rock");
      await flush();
      expect(asks().at(-1)).toEqual(["jazz"]);
      await unmount(component);
    });

    it("asks for a blocked user, whose figures no group sets", async () => {
      const { net, component } = await openGroups((groups) => ({
        ...told(groups),
        group: "default",
        blocked: true
      }));
      press("Blocked users");
      await flush();
      const { searchParams } = net.requests.at(-1)!.url;
      expect(searchParams.get("blocked")).toBe("true");
      expect(figureSource("Queue length")).toBe("Blocked users");
      await unmount(component);
    });

    it("ends on the groups chosen last, whatever becomes of the answers before", async () => {
      const waiting = new Map<string, (answer: unknown) => void>();
      const { component, asks } = await openGroups((groups) =>
        groups.length ? new Promise((done) => waiting.set(groups.join(), done)) : told(groups)
      );
      press("jazz");
      press("rock");
      press("jazz");
      await flush();
      expect(asks()).toEqual([[], ["jazz"]]);
      expect(busy()).toBe(true);
      waiting.get("jazz")!({ status: 500, body: { error: "No answer for jazz" } });
      await flush();
      expect(document.body.textContent).not.toContain("No answer for jazz");
      expect(busy()).toBe(true);
      expect(asks()).toEqual([[], ["jazz"], ["rock"]]);
      waiting.get("rock")!(told(["rock"]));
      await flush();
      expect(document.body.textContent).toContain("told rock");
      expect(busy()).toBe(false);
      await unmount(component);
    });

    it("follows the options, and drops a chosen group they no longer have", async () => {
      const { net, component, daemon, asks } = await openGroups(told);
      press("jazz");
      press("rock");
      await flush();
      const before = asks().length;
      daemon.groups = ["privileged", "rock", "default"];
      net.frame("application.options", {} as never);
      await flush();
      expect(asks().slice(before)).toEqual([["rock"]]);
      expect(toggles().map((b) => b.textContent?.trim())).not.toContain("jazz");
      expect(document.body.textContent).toContain("told rock");
      await unmount(component);
    });
  });

  it("writes a move still waiting when the page is left", async () => {
    const { net, component } = await start();
    button("Move rock up").click();
    flushSync();
    // left at once, inside the pause before the order is written
    unmount(component);
    await flush();
    const patch = net.requests.find((r) => r.method === "PATCH");
    expect(patch?.body).toMatchObject({
      set: { "transfers.group_order": ["privileged", "buddies", "rock", "jazz", "leechers"] }
    });
  });

  it("keeps a deleted group's name taken while its Undo waits", async () => {
    const { net, component } = await start();
    button("Delete group jazz").click();
    flushSync();
    expect(document.querySelector('[data-line="jazz"]')).toBeNull();
    button("New group").click();
    await flush();
    const name = document.querySelector<HTMLInputElement>("#group-name")!;
    name.value = "jazz";
    name.dispatchEvent(new Event("input", { bubbles: true }));
    flushSync();
    expect(name.getAttribute("aria-invalid")).toBe("true");
    expect(button("Create").disabled).toBe(true);
    expect(net.requests.filter((r) => r.method === "PATCH")).toEqual([]);
    unmount(component);
  });

  describe("with a daemon that refuses a write made against options it has changed since", () => {
    const openPage = async (groups: object[]) => {
      session.principal = { name: "me", role: "administrator" } as never;
      let options = view();
      let changes = 0;
      const net = fakeNetwork((url, method, body) => {
        if (url.pathname.endsWith("/options/view")) return structuredClone(options);
        if (url.pathname.endsWith("/groups")) return { groups };
        if (url.pathname.endsWith("/shares")) return {};
        if (method !== "PATCH") return undefined;
        const sent = body as {
          optionsRevision?: string;
          revision?: string;
          set: Record<string, unknown>;
        };
        const read = url.pathname.endsWith("/file") ? sent.optionsRevision : sent.revision;
        if (read !== options.revision) {
          return {
            status: 409,
            body: { error: "The options changed since they were read", detail: options.revision }
          };
        }
        options = structuredClone(options);
        options.revision = `changed ${++changes}`;
        for (const [key, value] of Object.entries(sent.set))
          held()[key.replace("transfers.", "")] = value;
        return written({ optionsRevision: options.revision });
      });
      /** the options of the groups as the daemon holds them */
      const held = () => (options.values as { transfers: Record<string, unknown> }).transfers;
      const component = mount(GroupsPage, { target: document.body });
      await flush();
      await flush();
      return { net, component, held };
    };

    it("makes two groups asked for at once, the second from the options the first left", async () => {
      const gone = (name: string) => ({ ...group(name), defined: false, members: 1 });
      const { net, component, held } = await openPage([
        group("buddies"),
        group("jazz"),
        gone("ska"),
        gone("dub")
      ]);
      const create = [...document.querySelectorAll<HTMLButtonElement>("button")].filter(
        (b) => b.textContent?.trim() === "Create group"
      );
      expect(create).toHaveLength(2);
      for (const b of create) b.click();
      await vi.waitFor(() =>
        expect(toasts.map((t) => t.text)).toEqual(
          expect.arrayContaining(["Group ska created", "Group dub created"])
        )
      );
      expect(Object.keys(held().groups as object).toSorted()).toEqual(
        [...NAMES, "dub", "ska"].toSorted()
      );
      expect(net.requests.filter((r) => r.method === "PATCH")).toHaveLength(2);
      unmount(component);
    });

    it("renames a group right after a move, both kept", async () => {
      const { net, component, held } = await openPage([
        group("buddies"),
        group("jazz"),
        group("rock"),
        group("leechers")
      ]);
      button("Move rock up").click();
      flushSync();
      button("Edit", document.querySelector('[data-line="jazz"]')!).click();
      flushSync();
      typeIn(document.querySelector<HTMLInputElement>("#group-name")!, "bebop");
      save().click();
      await vi.waitFor(() => expect(toasts.map((t) => t.text)).toEqual(["Group bebop saved"]));
      // past the pause a move waits before it is written
      await new Promise((done) => setTimeout(done, 700));
      expect(toasts).toHaveLength(1);
      expect(held().group_order).toEqual(["buddies", "rock", "bebop", "leechers"]);
      expect(Object.keys(held().groups as object).toSorted()).toEqual(
        [...NAMES.filter((name) => name !== "jazz"), "bebop"].toSorted()
      );
      expect(net.requests.filter((r) => r.method === "PATCH")).toHaveLength(2);
      unmount(component);
    });
  });

  it("moves, edits and deletes every group but everyone's, which is only edited", async () => {
    const { component } = await start();
    const buttons = (name: string) =>
      [...document.querySelectorAll(`[data-line="${name}"] button`)]
        .map((b) => b.getAttribute("aria-label") ?? b.textContent?.trim())
        .filter(Boolean);
    expect(buttons("privileged")).toEqual([
      "Move privileged up",
      "Move privileged down",
      "Edit",
      "Delete group privileged"
    ]);
    expect(buttons("default")).toEqual(["Edit"]);
    unmount(component);
  });

  it("moves a group by its buttons, keeping focus on the button pressed", async () => {
    const { component } = await start();
    const order = () =>
      [...document.querySelectorAll("li[data-line]")]
        .map((l) => l.getAttribute("data-line"))
        .filter((name) => name !== "privileged" && name !== "default");
    const press = async (label: string) => {
      const pressed = button(label);
      pressed.focus();
      pressed.click();
      await flush();
    };
    await press("Move jazz down");
    expect(order()).toEqual(["buddies", "rock", "jazz", "leechers"]);
    expect(document.activeElement?.getAttribute("aria-label")).toBe("Move jazz down");
    await press("Move jazz down");
    expect(order()).toEqual(["buddies", "rock", "leechers", "jazz"]);
    // at the bottom its down is off, so focus goes to its up
    expect(document.activeElement?.getAttribute("aria-label")).toBe("Move jazz up");
    unmount(component);
  });
});
