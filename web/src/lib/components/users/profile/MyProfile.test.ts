import { flushSync, mount, unmount } from "svelte";
import { afterEach, describe, expect, it, vi } from "vitest";

import { app } from "#lib/app.svelte.js";
import { session } from "#lib/session.svelte.js";
import { flush } from "#lib/testing/flush.js";
import { fakeNetwork } from "#lib/testing/network.js";
import { fakeOptions } from "#lib/testing/options.js";
import { ownProfile } from "#lib/users/profile.svelte.js";

import MyProfile from "./MyProfile.svelte";

vi.mock("$app/navigation", () => ({ beforeNavigate: () => {}, goto: vi.fn() }));

const file = { layer: "file", file: "config.toml" };

const own = {
  description: "hello",
  hasPicture: false,
  pictureUrl: null,
  uploadSlots: 2,
  freeUploadSlot: true,
  queueLength: 0,
  interests: { liked: ["jazz", "dub"], hated: ["polka"] },
  sources: { description: file, picture: { layer: "default" }, liked: file, hated: file }
};

describe("your own profile page", () => {
  let component: ReturnType<typeof mount> | null = null;
  afterEach(() => {
    if (component) unmount(component);
    component = null;
    session.principal = null;
    app.state = null;
    vi.unstubAllGlobals();
    document.body.innerHTML = "";
  });

  /** Signs in as an administrator who may edit the profile, and gives the options that hold it */
  const asAdmin = () => {
    session.principal = { name: "me", role: "Administrator" } as never;
    app.state = {
      user: {
        username: "me",
        statistics: { averageSpeed: 0, directoryCount: 2, fileCount: 30, uploadCount: 0 }
      },
      server: { state: "loggedIn" }
    } as never;
    vi.stubGlobal(
      "URL",
      Object.assign(URL, { createObjectURL: () => "blob:picked", revokeObjectURL: () => {} })
    );
    return fakeOptions({
      "soulseek.description": own.description,
      "soulseek.interests": own.interests
    });
  };
  /** The writes sent, in order */
  const writes = (net: ReturnType<typeof fakeNetwork>) =>
    net.requests
      .filter((r) => r.method !== "GET")
      .map((r) => `${r.method} ${r.url.pathname.replace("/api/v0", "")}`);
  /** What each save to the configuration file set */
  const saves = (net: ReturnType<typeof fakeNetwork>) =>
    net.requests.filter((r) => r.method === "PATCH").map((r) => (r.body as { set: object }).set);
  /** Mounts the page on the profile the test's network answers */
  const open = async () => {
    // the page asks for the profile once and keeps it, so it is read again for each test
    await ownProfile.loader.load();
    component = mount(MyProfile, { target: document.body });
    await flush();
  };
  const type = (text: string) => {
    const textarea = document.querySelector<HTMLTextAreaElement>("#profile-text")!;
    textarea.value = text;
    textarea.dispatchEvent(new Event("input", { bubbles: true }));
    flushSync();
  };
  const pickPicture = () => {
    const file = new File([new Uint8Array([0xff, 0xd8, 0xff])], "me.jpg", { type: "image/jpeg" });
    const input = document.querySelector<HTMLInputElement>('input[type="file"]')!;
    Object.defineProperty(input, "files", { value: [file], configurable: true });
    input.dispatchEvent(new Event("change", { bubbles: true }));
    flushSync();
  };
  const saveButton = () =>
    [...document.querySelectorAll("button")].find((b) => b.textContent?.trim() === "Save")!;

  it("previews a picked picture and changed text, and saves both", async () => {
    const options = asAdmin();
    const net = fakeNetwork((url, method, body) => {
      if (url.pathname.endsWith("/api/v0/profile")) return own;
      if (method === "PUT") return { status: 204 };
      return options.answer(url, method, body);
    });
    await open();

    expect(document.querySelector<HTMLTextAreaElement>("#profile-text")!.value).toBe("hello");
    type("plays bass\nlikes dub");
    pickPicture();

    // the preview and the card follow the draft before anything is saved
    expect([...document.querySelectorAll("img")].map((i) => i.getAttribute("src"))).toContain(
      "blob:picked"
    );
    expect(document.body.textContent).toContain("plays bass");
    // the card shows our own presence and share counts, not the directory's unknowns
    expect(document.body.textContent).toContain("Online");
    expect(document.body.textContent).toContain("30 files");
    expect(writes(net)).toEqual([]);

    saveButton().click();
    await flush();
    expect(writes(net)).toEqual(["PATCH /options/file", "PUT /profile/picture"]);
    expect(saves(net)).toEqual([{ "soulseek.description": "plays bass\nlikes dub" }]);
  });

  it("saves once, and keeps text typed while it saves as a change", async () => {
    const options = asAdmin();
    let reread: Promise<void> | null = null;
    const net = fakeNetwork(async (url, method, body) => {
      if (url.pathname.endsWith("/api/v0/profile")) {
        if (reread) await reread;
        return own;
      }
      if (method === "PUT") return { status: 204 };
      return options.answer(url, method, body);
    });
    await open();
    let release!: () => void;
    reread = new Promise((done) => (release = done));
    type("plays bass");
    pickPicture();
    saveButton().click();
    await flush();
    // the profile is read again after the writes, and the save is not over until it is
    expect(saveButton().disabled).toBe(true);
    saveButton().click();
    type("plays bass and drums");
    release();
    await flush();
    expect(writes(net)).toEqual(["PATCH /options/file", "PUT /profile/picture"]);
    expect(saveButton().disabled).toBe(false);
  });

  it("sends again only what failed to save", async () => {
    const options = asAdmin();
    const net = fakeNetwork((url, method, body) => {
      if (url.pathname.endsWith("/api/v0/profile")) return own;
      if (method === "PUT") return { status: 204 };
      return options.answer(url, method, body);
    });
    await open();
    // another admin saves a text of their own
    options.change({ "soulseek.description": "from elsewhere" });
    type("plays the tuba");
    pickPicture();
    saveButton().click();
    await flush();
    expect(document.body.textContent).toContain(
      "Profile text changed meanwhile. Check your changes and save again."
    );

    expect(options.value("soulseek.description")).toBe("from elsewhere");

    saveButton().click();
    await flush();
    expect(writes(net)).toEqual([
      "PATCH /options/file",
      "PATCH /options/file",
      "PUT /profile/picture"
    ]);
    expect(options.value("soulseek.description")).toBe("plays the tuba");
  });

  const dislikeBox = () => document.querySelector<HTMLInputElement>('[aria-label="Add dislike"]')!;
  const dislike = (interest: string) => {
    const box = dislikeBox();
    box.value = interest;
    box.dispatchEvent(new Event("input", { bubbles: true }));
    flushSync();
    box.closest("form")!.requestSubmit();
  };

  it("lands an interest added while the text and picture are saving", async () => {
    const options = asAdmin();
    let stored!: () => void;
    const upload = new Promise<void>((done) => (stored = done));
    fakeNetwork(async (url, method, body) => {
      if (url.pathname.endsWith("/api/v0/profile")) return own;
      if (method === "PUT") {
        options.change({ "soulseek.picture": "me.jpg" });
        await upload;
        return { status: 204 };
      }
      return options.answer(url, method, body);
    });
    await open();
    type("plays bass");
    pickPicture();
    saveButton().click();
    dislike("ska");
    await flush();
    // the upload is still answering, and the options it changed are not read again yet
    dislike("emo");
    await flush();
    stored();
    await flush();
    await flush();
    expect(options.value("soulseek.description")).toBe("plays bass");
    expect(options.value("soulseek.interests.hated")).toEqual(["polka", "ska", "emo"]);
  });

  it("lands a text saved while an interest is saving", async () => {
    const options = asAdmin();
    fakeNetwork((url, method, body) =>
      url.pathname.endsWith("/api/v0/profile") ? own : options.answer(url, method, body)
    );
    await open();
    type("plays bass");
    dislike("ska");
    saveButton().click();
    await flush();
    await flush();
    expect(options.value("soulseek.description")).toBe("plays bass");
    expect(options.value("soulseek.interests.hated")).toEqual(["polka", "ska"]);
  });

  it("keeps a text changed elsewhere while the save waited for an interest", async () => {
    const options = asAdmin();
    fakeNetwork((url, method, body) =>
      url.pathname.endsWith("/api/v0/profile") ? own : options.answer(url, method, body)
    );
    await open();
    options.change({ "soulseek.description": "from elsewhere" });
    type("plays bass");
    // refused, which reads the options again before the text's turn
    dislike("ska");
    saveButton().click();
    await flush();
    await flush();
    expect(options.value("soulseek.description")).toBe("from elsewhere");
    expect(document.body.textContent).toContain(
      "Profile text changed meanwhile. Check your changes and save again."
    );
  });

  it("saves interests as they change, each on one list only", async () => {
    const options = asAdmin();
    const net = fakeNetwork((url, method, body) =>
      url.pathname.endsWith("/api/v0/profile") ? own : options.answer(url, method, body)
    );
    await open();

    dislike(" jazz ");
    await flush();
    expect(saves(net)).toEqual([
      { "soulseek.interests.liked": ["dub"], "soulseek.interests.hated": ["polka", "jazz"] }
    ]);
    expect(dislikeBox().value).toBe("");
    expect(document.querySelector('[aria-label="Remove jazz"]')).not.toBeNull();

    // focus stays in the list a chip is taken off, and goes to its box once the list is empty
    document.querySelector<HTMLButtonElement>('[aria-label="Remove polka"]')!.click();
    await flush();
    expect(document.activeElement?.getAttribute("aria-label")).toBe("Remove jazz");
    document.querySelector<HTMLButtonElement>('[aria-label="Remove jazz"]')!.click();
    await flush();
    expect(document.activeElement).toBe(dislikeBox());
  });
});
