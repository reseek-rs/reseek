import { flushSync, mount, unmount } from "svelte";
import { afterEach, describe, expect, it, vi } from "vitest";

import { app } from "#lib/app.svelte.js";
import type { ConfigView } from "#lib/config/fields.js";
import fixture from "#lib/config/fixtures/view.json";
import { sections } from "#lib/config/sections.js";
import { toasts } from "#lib/feedback/toast.svelte.js";
import { changed, written } from "#lib/testing/fixtures.js";
import { flush } from "#lib/testing/flush.js";
import { fakeNetwork } from "#lib/testing/network.js";

import Section from "./Section.svelte";

const view = structuredClone(fixture) as unknown as ConfigView;

describe("a settings section", () => {
  let mounted: ReturnType<typeof mount>[] = [];
  afterEach(() => {
    for (const m of mounted) unmount(m);
    mounted = [];
    app.state = null;
    toasts.splice(0);
    document.body.innerHTML = "";
  });

  const render = (section: (typeof sections)[number], v: ConfigView = view) => {
    const target = document.createElement("div");
    document.body.append(target);
    mounted.push(
      mount(Section, { target, props: { section, view: v, onchanged: async () => {} } })
    );
    flushSync();
    return target;
  };

  /** Types `text` into the control `found` */
  const typeIn = (found: Element | null, text: string) => {
    const input = found as HTMLInputElement | HTMLTextAreaElement;
    input.value = text;
    input.dispatchEvent(new Event("input", { bubbles: true }));
    flushSync();
  };
  const buttonIn = (target: Element, name: string) =>
    [...target.querySelectorAll("button")].find(
      (b) => (b.getAttribute("aria-label") ?? b.textContent?.trim()) === name
    )!;

  it.each(sections.map((section) => [section.id, section] as const))(
    "has a control for every option of the %s section",
    (_, section) => {
      render(section);
      for (const field of section.fields) {
        expect(document.getElementById(field.key), field.key).not.toBeNull();
      }
    }
  );

  it("changes a secret only once something is typed, or it is cleared on purpose", () => {
    const auth = render(sections.find((s) => s.id === "authentication")!);
    const status = () => auth.querySelector('[aria-live="polite"]')!.textContent!.trim();
    const key = "web.authentication.password";
    auth.querySelector<HTMLButtonElement>(`[id="${key}"]`)!.click();
    flushSync();
    expect(status()).toBe("No changes");
    const input = auth.querySelector<HTMLInputElement>(`input[id="${key}"]`)!;
    const type = (text: string) => {
      input.value = text;
      input.dispatchEvent(new Event("input", { bubbles: true }));
      flushSync();
    };
    type("new password");
    expect(status()).toBe("1 setting changed");
    type("");
    expect(status()).toBe("No changes");
    const clear = [...auth.querySelectorAll("button")].find(
      (b) => b.textContent?.trim() === "Clear"
    )!;
    clear.click();
    flushSync();
    expect(status()).toBe("1 setting changed");
  });

  it("says what auto stands for while the option holds it", () => {
    app.state = { process: { autoAnalysisWorkers: 4 } } as never;
    const analysis = render(sections.find((s) => s.id === "analysis")!);
    const input = analysis.querySelector<HTMLInputElement>('input[id="analysis.workers"]')!;
    const hint = () => analysis.querySelector('[id="analysis.workers-auto"]')?.textContent;
    const type = (text: string) => {
      input.value = text;
      input.dispatchEvent(new Event("input", { bubbles: true }));
      flushSync();
    };
    expect(input.value).toBe("auto");
    expect(hint()).toBe("4 files at once");
    type("3");
    expect(hint()).toBeUndefined();
    type("AUTO");
    expect(hint()).toBe("4 files at once");
    expect(input.getAttribute("aria-describedby")).toContain("analysis.workers-auto");

    // the scan workers hold auto as no value, and read the same
    const shares = render(sections.find((s) => s.id === "shares")!);
    expect(shares.querySelector<HTMLInputElement>('input[id="shares.cache.workers"]')!.value).toBe(
      "auto"
    );
    expect(shares.querySelector('[id="shares.cache.workers-auto"]')?.textContent).toBe(
      "One file per processor at once"
    );
  });

  it("tests each configured identity provider's discovery and shows what it found", async () => {
    const v = structuredClone(view);
    (v.values as { web: { authentication: { oidc: unknown } } }).web.authentication.oidc = {
      home: { issuer: "https://id.example" }
    };
    const answer = {
      ok: true,
      issuer: "https://id.example",
      error: null,
      endpoints: { authorization: "https://id.example/auth", token: "t", jwks: "j" }
    };
    const fetcher = vi.fn<(request: Request) => Promise<Response>>(
      async () =>
        new Response(JSON.stringify(answer), { headers: { "Content-Type": "application/json" } })
    );
    vi.stubGlobal("fetch", fetcher);
    const auth = render(
      sections.find((s) => s.id === "authentication")!,
      v
    );
    const button = [...auth.querySelectorAll("button")].find((b) =>
      b.textContent?.includes("Test discovery: home")
    )!;
    button.click();
    await vi.waitFor(() => expect(auth.textContent).toContain("Passed"));
    expect(new URL(fetcher.mock.calls[0][0].url).pathname).toBe("/api/v0/auth/oidc/home/test");
    expect(auth.textContent).toContain("https://id.example/auth");
    vi.unstubAllGlobals();
  });

  it("shows a saved secret as set again, with nothing left to save", async () => {
    const fetcher = vi.fn<(request: Request) => Promise<Response>>(async () =>
      Response.json(written())
    );
    vi.stubGlobal("fetch", fetcher);
    const auth = render(sections.find((s) => s.id === "authentication")!);
    const status = () => auth.querySelector('[aria-live="polite"]')!.textContent!.trim();
    const key = "web.authentication.password";
    auth.querySelector<HTMLButtonElement>(`[id="${key}"]`)!.click();
    flushSync();
    const input = auth.querySelector<HTMLInputElement>(`input[id="${key}"]`)!;
    input.value = "new password";
    input.dispatchEvent(new Event("input", { bubbles: true }));
    flushSync();
    const save = [...auth.querySelectorAll("button")].find(
      (b) => b.textContent?.trim() === "Save"
    )!;
    save.click();
    await vi.waitFor(() => expect(status()).toBe("No changes"));
    const body = await fetcher.mock.calls[0][0].json();
    expect(body.set).toEqual({ [key]: "new password" });
    flushSync();
    expect(auth.querySelector(`input[id="${key}"]`)).toBeNull();
    expect(auth.querySelector(`button[id="${key}"]`)!.textContent).toContain("Change");
    expect(save.disabled).toBe(true);
    vi.unstubAllGlobals();
  });

  it("says on an agent's row that another device is connected as it", () => {
    const v = structuredClone(view);
    (v.values as { relay: { agents: unknown } }).relay.agents = {
      nas: { instance_name: "*****", secret: "*****", cidr: "0.0.0.0/0" },
      laptop: { instance_name: "*****", secret: "*****", cidr: "0.0.0.0/0" }
    };
    app.state = {
      relay: {
        enabled: true,
        agents: [],
        refusedDevices: [
          {
            entry: "nas",
            ipAddress: "192.168.1.9",
            device: "5e6f7a8b",
            refusedAt: "2026-11-14T10:00:00Z"
          }
        ]
      }
    } as never;
    const relay = render(
      sections.find((s) => s.id === "relay")!,
      v
    );
    /** What follows the row named `name` before the next row */
    const under = (name: string) => {
      const rows = [...relay.querySelectorAll("tr[data-row]")];
      const row = rows.find((tr) => tr.querySelector("input")!.value === name)!;
      const next = row.nextElementSibling;
      return next && !next.hasAttribute("data-row") ? next.textContent!.trim() : "";
    };
    expect(under("nas")).toBe("Another device is connected as this agent");
    expect(under("laptop")).toBe("");
  });

  it("keeps a table's hidden secret unless something is typed in its place", async () => {
    const fetcher = vi.fn<(request: Request) => Promise<Response>>(async () =>
      Response.json(written())
    );
    vi.stubGlobal("fetch", fetcher);
    const v = structuredClone(view);
    (v.values as { web: { authentication: { api_keys: unknown } } }).web.authentication.api_keys = {
      robot: { key: "*****", role: "administrator", cidr: "10.0.0.0/8" }
    };
    const auth = render(
      sections.find((s) => s.id === "authentication")!,
      v
    );
    const status = () => auth.querySelector('[aria-live="polite"]')!.textContent!.trim();
    const type = (label: string, text: string) => {
      const input = auth.querySelector<HTMLInputElement>(`input[aria-label="${label}"]`)!;
      input.value = text;
      input.dispatchEvent(new Event("input", { bubbles: true }));
      flushSync();
    };
    /** Saves, and returns the robot entry the save sent */
    const saved = async () => {
      const calls = fetcher.mock.calls.length;
      [...auth.querySelectorAll("button")].find((b) => b.textContent?.trim() === "Save")!.click();
      await vi.waitFor(() => expect(status()).toBe("No changes"));
      const body = await fetcher.mock.calls[calls][0].json();
      return body.set["web.authentication.api_keys"].robot;
    };

    // another cell changed: the secret goes back as it was shown
    type("Networks of robot", "192.168.0.0/16");
    expect(await saved()).toEqual({ key: "*****", role: "administrator", cidr: "192.168.0.0/16" });
    // typed into and emptied again: still kept, not taken out
    type("Networks of robot", "10.0.0.1/32");
    type("Key of robot", "a");
    type("Key of robot", "");
    expect(await saved()).toEqual({ key: "*****", role: "administrator", cidr: "10.0.0.1/32" });
    // typed: sent
    type("Key of robot", "robot-key-0123456789");
    expect(await saved()).toEqual({
      key: "robot-key-0123456789",
      role: "administrator",
      cidr: "10.0.0.0/8"
    });
    vi.unstubAllGlobals();
  });

  it("puts a changed option back to its default by taking it out of the file", async () => {
    const fetcher = vi.fn<(request: Request) => Promise<Response>>(async () =>
      Response.json(written())
    );
    vi.stubGlobal("fetch", fetcher);
    const v = structuredClone(view);
    (v.values as { web: { port: number } }).web.port = 6000;
    v.fields["web.port"].source = { layer: "file", file: "config.toml" };
    const web = render(
      sections.find((s) => s.id === "web")!,
      v
    );
    // the help sits in the row's first part, the restore button after the control
    const row = (key: string) =>
      web.querySelector(`[id="${key}-help"]`)!.parentElement!.parentElement!;
    const restore = (key: string) =>
      [...row(key).querySelectorAll("button")].find((b) =>
        b.getAttribute("aria-label")?.startsWith("Restore default")
      );
    const reset = restore("web.port")!;
    // a field already at its default has no marker
    expect(restore("web.ui")).toBeUndefined();
    reset.click();
    flushSync();
    expect(web.querySelector<HTMLInputElement>('[id="web.port"]')!.value).toBe("5030");
    [...web.querySelectorAll("button")].find((b) => b.textContent?.trim() === "Save")!.click();
    await vi.waitFor(() => expect(fetcher).toHaveBeenCalled());
    const body = await fetcher.mock.calls[0][0].json();
    expect(body).toMatchObject({ set: {}, unset: ["web.port"] });
    vi.unstubAllGlobals();
  });

  describe("a save of an option overridden at runtime", () => {
    /** The web section with a port of 6000 set over the file's 5030, which `answer` saves */
    const saveOverridden = async (answer: (path: string) => unknown) => {
      const net = fakeNetwork((url) => answer(url.pathname));
      const v = structuredClone(view);
      (v.values as { web: { port: number } }).web.port = 6000;
      v.overrides = { "web.port": {} } as unknown as ConfigView["overrides"];
      const web = render(
        sections.find((s) => s.id === "web")!,
        v
      );
      typeIn(web.querySelector('[id="web.port"]'), "5030");
      buttonIn(web, "Save").click();
      await vi.waitFor(() => expect(toasts).toHaveLength(1));
      await flush();
      vi.unstubAllGlobals();
      return { net, web };
    };

    it("ends the override, so the file's own value takes effect", async () => {
      const { net } = await saveOverridden((path) =>
        path.endsWith("/file") ? written({ optionsRevision: "saved" }) : changed()
      );
      expect(net.requests.map((r) => r.url.pathname)).toEqual([
        "/api/v0/options/file",
        "/api/v0/options"
      ]);
      expect(net.requests[0].body).toMatchObject({ set: { "web.port": 5030 } });
      expect(net.requests[1].body).toEqual({
        set: {},
        unset: ["web.port"],
        expiresIn: null,
        revision: "saved"
      });
    });

    it("keeps the edit when the override can't be ended", async () => {
      const { web } = await saveOverridden((path) =>
        path.endsWith("/file") ? written() : { status: 500, body: { error: "The disk is full" } }
      );
      expect(toasts.map((t) => t.text)).toEqual(["The disk is full"]);
      expect(web.querySelector<HTMLInputElement>('[id="web.port"]')!.value).toBe("5030");
      expect(web.querySelector('[aria-live="polite"]')!.textContent).toContain("1 setting changed");
    });
  });

  it("takes a group that can no longer be picked off a share", async () => {
    const v = structuredClone(view);
    (v.values as { shares: { visible_to: unknown } }).shares.visible_to = { rare: ["friends"] };
    const shares = render(
      sections.find((s) => s.id === "shares")!,
      v
    );
    const trigger = shares.querySelector('button[aria-label="Visible to of rare: friends"]')!;
    trigger.dispatchEvent(new PointerEvent("pointerdown", { bubbles: true, button: 0 }));
    await flush();
    const items = [...document.querySelectorAll<HTMLElement>("[role=menuitemcheckbox]")];
    const friends = items.find((i) => i.textContent?.trim() === "friends")!;
    expect(friends.getAttribute("aria-checked")).toBe("true");
    friends.click();
    await flush();
    expect(trigger.getAttribute("aria-label")).toBe("Visible to of rare: No one");
  });

  it("keeps a value a read-only file holds, saying why it can't be cleared", async () => {
    const fetcher = vi.fn<(request: Request) => Promise<Response>>(async () =>
      Response.json(written())
    );
    vi.stubGlobal("fetch", fetcher);
    const v = structuredClone(view);
    v.files[0].writable = false;
    (v.values as { analysis: { timeout: string } }).analysis.timeout = "5m";
    v.fields["analysis.timeout"].source = { layer: "file", file: "config.toml" };
    const target = render(
      sections.find((s) => s.id === "analysis")!,
      v
    );
    const reason = "Set in config.toml, so it can't be cleared here";
    const restore = [...target.querySelectorAll("button")].find(
      (b) => b.getAttribute("aria-label") === "Restore default of Time limit per file"
    )!;
    expect(restore.getAttribute("aria-disabled")).toBe("true");
    restore.click();
    flushSync();
    const input = target.querySelector<HTMLInputElement>('[id="analysis.timeout"]')!;
    expect(input.value).toBe("5m");
    // emptied by hand, the apply refuses it under the field and sends nothing
    input.value = "";
    input.dispatchEvent(new Event("input", { bubbles: true }));
    flushSync();
    const trigger = [...target.querySelectorAll("button")].find((b) =>
      b.textContent?.includes("Apply at runtime")
    )!;
    trigger.dispatchEvent(new PointerEvent("pointerdown", { bubbles: true, button: 0 }));
    await flush();
    [...document.querySelectorAll<HTMLElement>("[role=menuitem]")]
      .find((i) => i.textContent?.trim() === "Until removed")!
      .click();
    await flush();
    expect(fetcher).not.toHaveBeenCalled();
    expect(target.querySelector('[role="alert"]')?.textContent).toContain(reason);
    vi.unstubAllGlobals();
  });

  it("names the drafts Copy as Nix leaves out as not valid", async () => {
    const copied: string[] = [];
    vi.stubGlobal("navigator", {
      ...navigator,
      clipboard: { writeText: async (text: string) => void copied.push(text) }
    });
    const web = render(sections.find((s) => s.id === "web")!);
    const input = web.querySelector<HTMLInputElement>('[id="web.port"]')!;
    input.value = "lots";
    input.dispatchEvent(new Event("input", { bubbles: true }));
    flushSync();
    [...web.querySelectorAll("button")]
      .find((b) => b.textContent?.includes("Copy as Nix"))!
      .click();
    await flush();
    expect(web.textContent).toContain("Left out as not valid: HTTP port");
    expect(copied).toHaveLength(1);
    expect(copied[0]).not.toContain("lots");
    vi.unstubAllGlobals();
  });

  it("leaves every secret out of Copy as Nix, typed, unset or in a table", async () => {
    const copied: string[] = [];
    vi.stubGlobal("navigator", {
      ...navigator,
      clipboard: { writeText: async (text: string) => void copied.push(text) }
    });
    const v = structuredClone(view);
    (v.values as { web: { authentication: { api_keys: unknown } } }).web.authentication.api_keys = {
      robot: { key: "robot-key-typed", role: "administrator", cidr: "10.0.0.0/8" }
    };
    const auth = render(
      sections.find((s) => s.id === "authentication")!,
      v
    );
    const key = "web.authentication.password";
    auth.querySelector<HTMLButtonElement>(`[id="${key}"]`)!.click();
    flushSync();
    const input = auth.querySelector<HTMLInputElement>(`input[id="${key}"]`)!;
    input.value = "hunter2-typed";
    input.dispatchEvent(new Event("input", { bubbles: true }));
    flushSync();
    [...auth.querySelectorAll("button")]
      .find((b) => b.textContent?.includes("Copy as Nix"))!
      .click();
    await flush();
    expect(copied).toHaveLength(1);
    expect(copied[0]).not.toContain("hunter2-typed");
    expect(copied[0]).not.toContain("password");
    expect(copied[0]).not.toContain("api_key =");
    expect(copied[0]).not.toContain("robot-key-typed");
    expect(copied[0]).toContain('cidr = "10.0.0.0/8";');
    vi.unstubAllGlobals();
  });

  it("shows only the options the search finds, keeping the others' edits", () => {
    const target = document.createElement("div");
    document.body.append(target);
    const props = $state({
      section: sections.find((s) => s.id === "web")!,
      view,
      onchanged: async () => {},
      query: ""
    });
    mounted.push(mount(Section, { target, props }));
    flushSync();
    const port = () => target.querySelector<HTMLInputElement>('[id="web.port"]')!;
    port().value = "6001";
    port().dispatchEvent(new Event("input", { bubbles: true }));
    props.query = "url base";
    flushSync();
    const shown = [...target.querySelectorAll("label")].filter((l) => !l.closest(".hidden"));
    const keys = shown.map((l) => l.getAttribute("for"));
    expect(keys).toContain("web.url_base");
    expect(keys).not.toContain("web.port");
    props.query = "";
    flushSync();
    expect(port().value).toBe("6001");
  });

  it("keeps an edit made while the save of that option runs", async () => {
    let answer!: () => void;
    vi.stubGlobal(
      "fetch",
      vi.fn(
        () =>
          new Promise<Response>(
            (resolve) => (answer = () => resolve(Response.json(written({ applied: ["web.port"] }))))
          )
      )
    );
    const target = document.createElement("div");
    document.body.append(target);
    const props = $state({
      section: sections.find((s) => s.id === "web")!,
      view,
      // the daemon now runs what the save sent
      onchanged: async () => {
        const next = structuredClone(view);
        (next.values as { web: { port: number } }).web.port = 6001;
        props.view = next;
      }
    });
    mounted.push(mount(Section, { target, props }));
    flushSync();
    const port = () => target.querySelector<HTMLInputElement>('[id="web.port"]')!;
    const type = (text: string) => {
      port().value = text;
      port().dispatchEvent(new Event("input", { bubbles: true }));
      flushSync();
    };
    type("6001");
    [...target.querySelectorAll("button")].find((b) => b.textContent?.trim() === "Save")!.click();
    await vi.waitFor(() => expect(answer).toBeTypeOf("function"));
    type("6002");
    answer();
    await flush();
    expect(port().value).toBe("6002");
    expect(target.querySelector('[aria-live="polite"]')!.textContent).toContain(
      "1 setting changed"
    );
    vi.unstubAllGlobals();
  });

  it("names an option of ours changed again elsewhere between the files of one save", async () => {
    let writes = 0;
    vi.stubGlobal(
      "fetch",
      vi.fn(async () =>
        ++writes === 1
          ? Response.json(written({ optionsRevision: "ours" }))
          : Response.json(
              { error: "The options changed since they were read", detail: "theirs" },
              { status: 409 }
            )
      )
    );
    const v = structuredClone(view);
    v.files.push({ ...v.files[0], name: "config.d/10-limits.toml" });
    v.fields["transfers.upload.slots"].file = "config.d/10-limits.toml";
    const target = document.createElement("div");
    document.body.append(target);
    const props = $state({
      section: sections.find((s) => s.id === "transfers")!,
      view: v,
      // config.toml goes first: our download slots were written, then another admin set them
      // again before the drop-in's write
      onchanged: async () => {
        const next = structuredClone(v);
        (next.values as { transfers: { download: { slots: number } } }).transfers.download.slots =
          9;
        props.view = next;
      }
    });
    mounted.push(mount(Section, { target, props }));
    flushSync();
    const type = (key: string, text: string) => {
      const input = target.querySelector<HTMLInputElement>(`[id="${key}"]`)!;
      input.value = text;
      input.dispatchEvent(new Event("input", { bubbles: true }));
      flushSync();
    };
    type("transfers.upload.slots", "7");
    type("transfers.download.slots", "3");
    [...target.querySelectorAll("button")].find((b) => b.textContent?.trim() === "Save")!.click();
    await vi.waitFor(() =>
      expect(toasts.map((t) => t.text)).toEqual([
        "Download slots changed meanwhile. Check your changes and save again."
      ])
    );
    vi.unstubAllGlobals();
  });

  it("keeps an edit and says what changed when the options changed since they were read", async () => {
    const asked: unknown[] = [];
    vi.stubGlobal(
      "fetch",
      vi.fn(async (request: Request) => {
        asked.push(await request.json());
        return Response.json(
          { error: "The options changed since they were read", detail: "second" },
          { status: 409 }
        );
      })
    );
    const target = document.createElement("div");
    document.body.append(target);
    const props = $state({
      section: sections.find((s) => s.id === "web")!,
      view,
      // another admin saved the same option first
      onchanged: async () => {
        const next = structuredClone(view);
        next.revision = "second";
        (next.values as { web: { port: number } }).web.port = 6005;
        props.view = next;
      }
    });
    mounted.push(mount(Section, { target, props }));
    flushSync();
    const port = () => target.querySelector<HTMLInputElement>('[id="web.port"]')!;
    port().value = "6001";
    port().dispatchEvent(new Event("input", { bubbles: true }));
    flushSync();
    [...target.querySelectorAll("button")].find((b) => b.textContent?.trim() === "Save")!.click();
    await vi.waitFor(() =>
      expect(toasts.map((t) => t.text)).toContain(
        "HTTP port changed meanwhile. Check your changes and save again."
      )
    );
    expect(asked[0]).toMatchObject({ optionsRevision: "fixture" });
    expect(port().value).toBe("6001");
    expect(target.textContent).toContain("The running value has changed");
    vi.unstubAllGlobals();
  });

  it("saves after an apply that is still running, rather than skipping the save", async () => {
    const asked: { path: string; body: unknown }[] = [];
    let answerApply!: () => void;
    vi.stubGlobal(
      "fetch",
      vi.fn(async (request: Request) => {
        const path = new URL(request.url).pathname;
        asked.push({ path, body: await request.json() });
        if (path.endsWith("/options")) await new Promise<void>((done) => (answerApply = done));
        return Response.json(written());
      })
    );
    // the time limit lives in a file that can't be written, so it is applied at runtime
    const v = structuredClone(view);
    v.files.push({ ...v.files[0], name: "ro.toml", writable: false, readOnlyReason: "mounted" });
    v.fields["analysis.timeout"].file = "ro.toml";
    const target = document.createElement("div");
    document.body.append(target);
    const component = mount(Section, {
      target,
      props: {
        section: sections.find((s) => s.id === "analysis")!,
        view: v,
        onchanged: async () => {}
      }
    });
    mounted.push(component);
    flushSync();
    const type = (key: string, text: string) => {
      const input = target.querySelector<HTMLInputElement>(`[id="${key}"]`)!;
      input.value = text;
      input.dispatchEvent(new Event("input", { bubbles: true }));
      flushSync();
    };
    type("analysis.timeout", "5m");
    type("analysis.max_full_minutes", "20");
    const trigger = [...target.querySelectorAll("button")].find((b) =>
      b.textContent?.includes("Apply at runtime")
    )!;
    trigger.dispatchEvent(new PointerEvent("pointerdown", { bubbles: true, button: 0 }));
    await flush();
    [...document.querySelectorAll<HTMLElement>("[role=menuitem]")]
      .find((i) => i.textContent?.trim() === "Until removed")!
      .click();
    await flush();
    expect(asked.map((a) => a.path)).toEqual(["/api/v0/options"]);

    // the page's Save all, while the apply runs
    const saved = (component as unknown as { save: () => Promise<unknown> }).save();
    answerApply();
    await saved;
    expect(asked.map((a) => a.path)).toEqual(["/api/v0/options", "/api/v0/options/file"]);
    expect(asked[1].body).toMatchObject({ set: { "analysis.max_full_minutes": 20 } });
    vi.unstubAllGlobals();
  });

  it("keeps a wide table's row open while it is typed in", async () => {
    const v = structuredClone(view);
    (v.values as { web: { authentication: { oidc: unknown } } }).web.authentication.oidc = {
      home: { issuer: "https://id.example", client_id: "reseek" }
    };
    const auth = render(
      sections.find((s) => s.id === "authentication")!,
      v
    );
    const input = () =>
      auth.querySelector<HTMLInputElement>('input[aria-label="Client ID of home"]');
    const toggle = [...auth.querySelectorAll<HTMLButtonElement>("button[aria-expanded]")].find(
      (b) => b.textContent?.trim() === "home"
    )!;
    // a closed row's fields are not on the page
    expect(input()).toBeNull();
    toggle.click();
    await flush();
    for (const text of ["reseek2", "reseek23"]) {
      input()!.value = text;
      input()!.dispatchEvent(new Event("input", { bubbles: true }));
      flushSync();
      expect(toggle.getAttribute("aria-expanded")).toBe("true");
      expect(input()).not.toBeNull();
    }
  });

  it("saves the settings and answers of a group, and those left alone", async () => {
    const fetcher = vi.fn<(request: Request) => Promise<Response>>(async () =>
      Response.json(written())
    );
    vi.stubGlobal("fetch", fetcher);
    const v = structuredClone(view);
    (v.values as { transfers: { groups: unknown } }).transfers.groups = {
      friends: {
        color: "red",
        countries: [],
        upload: { slots: 0, speed_limit: null, limits: { daily: { files: 5 } } },
        answers: { description: "", picture: "/a.png", queue_length: "real", refusal_reason: null }
      }
    };
    const groups = render(
      sections.find((s) => s.id === "groups")!,
      v
    );
    const toggle = [...groups.querySelectorAll<HTMLButtonElement>("button[aria-expanded]")].find(
      (b) => b.textContent?.trim() === "friends"
    )!;
    toggle.click();
    await flush();
    const cell = (label: string) => groups.querySelector(`[aria-label="${label} of friends"]`);
    typeIn(cell("Speed limit (KiB/s)"), "-1");
    expect(groups.textContent).toContain("Speed limit (KiB/s) must be at least 0");
    typeIn(cell("Speed limit (KiB/s)"), "100");
    typeIn(cell("Daily files"), "");
    typeIn(cell("Place in queue"), "3");
    typeIn(cell("Profile picture"), "");
    buttonIn(groups, "Built-in message for Limit message of friends").click();
    flushSync();
    buttonIn(groups, "Save").click();
    await vi.waitFor(() => expect(fetcher).toHaveBeenCalled());
    const body = await fetcher.mock.calls[0][0].json();
    expect(body.set).toEqual({
      "transfers.groups": {
        friends: {
          color: "red",
          countries: [],
          upload: { slots: 0, speed_limit: 100 },
          answers: {
            description: "",
            queue_length: "real",
            queue_place: 3,
            refusal_reason: ""
          }
        }
      }
    });
    vi.unstubAllGlobals();
  });

  it("saves every rule of a group, and offers everyone's group none", async () => {
    const net = fakeNetwork(() => written());
    const groups = render(sections.find((s) => s.id === "groups")!);
    const open = async (name: string) => {
      [...groups.querySelectorAll<HTMLButtonElement>("button[aria-expanded]")]
        .find((b) => b.textContent?.trim() === name)!
        .click();
      await flush();
    };
    const cell = (label: string) => groups.querySelector<HTMLElement>(`[aria-label="${label}"]`);
    await open("default");
    expect(cell("Buddies of default")).toBeNull();
    expect(cell("Upload slots of default")).not.toBeNull();
    expect(cell("Queued files of default")).not.toBeNull();
    expect(cell("Remove default")).toBeNull();
    expect(cell("Remove leechers")).not.toBeNull();

    await open("leechers");
    cell("Buddies of leechers")!.click();
    flushSync();
    cell("Privileged users of leechers")!.click();
    flushSync();
    typeIn(cell("Shares fewer files than of leechers"), "500");
    typeIn(cell("Shares fewer folders than of leechers"), "20");
    typeIn(cell("Countries of leechers"), "SE\nNO");
    buttonIn(groups, "Save").click();
    await vi.waitFor(() => expect(net.requests).toHaveLength(1));
    expect(net.requests[0].body).toMatchObject({
      set: {
        "transfers.groups": {
          leechers: {
            buddies: true,
            privileged: true,
            shares_fewer_than: { files: 500, directories: 20 },
            countries: ["SE", "NO"]
          }
        }
      }
    });
    vi.unstubAllGlobals();
  });

  it("says everyone's empty counts are the global setting", async () => {
    const groups = render(sections.find((s) => s.id === "groups")!);
    for (const b of groups.querySelectorAll<HTMLButtonElement>("button[aria-expanded]")) {
      if (["default", "leechers"].includes(b.textContent!.trim())) b.click();
    }
    await flush();
    const empty = (label: string) =>
      groups.querySelector<HTMLInputElement>(`input[aria-label="${label}"]`)!.placeholder;
    expect(empty("Upload slots of default")).toBe("global setting");
    expect(empty("Queued files of default")).toBe("global setting");
    expect(empty("Upload slots of leechers")).toBe("not set");
  });

  it("sets a group's text to none, then back to not set", async () => {
    const fetcher = vi.fn<(request: Request) => Promise<Response>>(async () =>
      Response.json(written())
    );
    vi.stubGlobal("fetch", fetcher);
    const v = structuredClone(view);
    const saved = async (held: string | null) => {
      const calls = fetcher.mock.calls.length;
      (v.values as { transfers: { groups: unknown } }).transfers.groups = {
        friends: { answers: { description: held, queue_length: 3 } }
      };
      const groups = render(
        sections.find((s) => s.id === "groups")!,
        structuredClone(v)
      );
      [...groups.querySelectorAll<HTMLButtonElement>("button[aria-expanded]")]
        .find((b) => b.textContent?.trim() === "friends")!
        .click();
      await flush();
      buttonIn(groups, "No text for Profile text of friends").click();
      flushSync();
      buttonIn(groups, "Save").click();
      await vi.waitFor(() => expect(fetcher.mock.calls.length).toBe(calls + 1));
      const { set } = await fetcher.mock.calls[calls][0].json();
      document.body.innerHTML = "";
      return set["transfers.groups"].friends.answers;
    };
    expect(await saved(null)).toEqual({ description: "", queue_length: 3 });
    expect(await saved("")).toEqual({ queue_length: 3 });
    vi.unstubAllGlobals();
  });

  it("adds a share only some groups see as seen by no one, until groups are picked", async () => {
    const fetcher = vi.fn<(request: Request) => Promise<Response>>(async () =>
      Response.json(written())
    );
    vi.stubGlobal("fetch", fetcher);
    const v = structuredClone(view);
    (v.values as { shares: { visible_to: unknown } }).shares.visible_to = { rare: ["buddies"] };
    const shares = render(
      sections.find((s) => s.id === "shares")!,
      v
    );
    buttonIn(shares, "Add to Shares only some groups see").click();
    flushSync();
    typeIn(shares.querySelector('[aria-label="Share of row 2"]'), "Music");
    buttonIn(shares, "Save").click();
    await vi.waitFor(() => expect(fetcher).toHaveBeenCalled());
    const body = await fetcher.mock.calls[0][0].json();
    expect(body.set).toEqual({ "shares.visible_to": { rare: ["buddies"], Music: [] } });
    vi.unstubAllGlobals();
  });

  it("offers Save and Apply only for the changes each writes", async () => {
    const fetcher = vi.fn<(request: Request) => Promise<Response>>(async () =>
      Response.json(written())
    );
    vi.stubGlobal("fetch", fetcher);
    // the profile text lives in a file that can't be written, so it is applied at runtime
    const v = structuredClone(view);
    v.files.push({ ...v.files[0], name: "ro.toml", writable: false, readOnlyReason: "mounted" });
    v.fields["soulseek.description"].file = "ro.toml";
    const target = render(
      sections.find((s) => s.id === "soulseek")!,
      v
    );
    const button = (text: string) =>
      [...target.querySelectorAll("button")].find((b) => b.textContent?.includes(text))!;
    const type = (key: string, text: string) => {
      const input = target.querySelector<HTMLInputElement | HTMLTextAreaElement>(`[id="${key}"]`)!;
      input.value = text;
      input.dispatchEvent(new Event("input", { bubbles: true }));
      flushSync();
    };
    type("soulseek.description", "Hello");
    expect(button("Save").disabled).toBe(true);
    expect(button("Apply at runtime").disabled).toBe(false);
    type("soulseek.description", "A reseek user.");
    type("soulseek.username", "someone");
    expect(button("Save").disabled).toBe(false);
    expect(button("Apply at runtime").disabled).toBe(true);
    // the page's Save all with nothing of this section's to save sends nothing and says nothing
    type("soulseek.username", "");
    type("soulseek.description", "Hello");
    toasts.splice(0);
    const component = mounted[mounted.length - 1] as unknown as { save: () => Promise<unknown> };
    await component.save();
    expect(fetcher).not.toHaveBeenCalled();
    expect(toasts).toHaveLength(0);
    vi.unstubAllGlobals();
  });

  it("keeps saying a running value changed under an edit across later reloads", async () => {
    const target = document.createElement("div");
    document.body.append(target);
    const props = $state({
      section: sections.find((s) => s.id === "web")!,
      view,
      onchanged: async () => {}
    });
    mounted.push(mount(Section, { target, props }));
    flushSync();
    let current = view;
    const reload = (change: (values: { web: Record<string, unknown> }) => void) => {
      current = structuredClone(current);
      change(current.values as { web: Record<string, unknown> });
      props.view = current;
      flushSync();
    };
    const port = () => target.querySelector<HTMLInputElement>('[id="web.port"]')!;
    port().value = "6001";
    port().dispatchEvent(new Event("input", { bubbles: true }));
    flushSync();
    reload((values) => (values.web.port = 6005));
    expect(target.textContent).toContain("The running value has changed");
    // another option changes: the edit still stands to overwrite the other change
    reload((values) => (values.web.url_base = "/other"));
    expect(target.textContent).toContain("The running value has changed");
    // the edit made the same as what runs: nothing left to warn about
    port().value = "6005";
    port().dispatchEvent(new Event("input", { bubbles: true }));
    flushSync();
    reload((values) => (values.web.url_base = "/again"));
    expect(target.textContent).not.toContain("The running value has changed");
  });
});
