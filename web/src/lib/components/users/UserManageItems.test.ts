import { flushSync, mount, unmount } from "svelte";
import { afterEach, expect, it, vi } from "vitest";

import { app } from "#lib/app.svelte.js";
import { session } from "#lib/session.svelte.js";
import { userSummary } from "#lib/testing/fixtures.js";
import { flush } from "#lib/testing/flush.js";
import { fakeNetwork } from "#lib/testing/network.js";
import { users } from "#lib/users/users.svelte.js";

import Username from "./Username.svelte";

afterEach(() => {
  session.principal = null;
  app.state = null;
  app.options = null;
  users.clear();
  vi.unstubAllGlobals();
  document.body.innerHTML = "";
});

it("puts a user by hand in a group a rule already puts them in", async () => {
  session.principal = { name: "me", role: "readWrite" } as never;
  app.state = { user: { username: "me" } } as never;
  app.options = {
    transfers: { groups: { pals: { buddies: true }, jazz: {}, default: {} } }
  } as never;
  const alice = userSummary("alice", {
    groups: [
      { name: "pals", rules: ["buddies"], defined: true, uploadSettings: false, blockedFrom: [] },
      { name: "jazz", rules: ["manual"], defined: true, uploadSettings: false, blockedFrom: [] }
    ]
  });
  const net = fakeNetwork((_, method) => (method === "PUT" ? {} : alice));
  const component = mount(Username, { target: document.body, props: { name: "alice" } });
  flushSync();
  document
    .querySelector("a")!
    .dispatchEvent(new MouseEvent("contextmenu", { bubbles: true, cancelable: true }));
  await flush();
  const groups = [...document.querySelectorAll<HTMLElement>("[role=menuitem]")].find(
    (i) => i.textContent?.trim() === "Groups"
  )!;
  groups.click();
  await flush();
  const items = [...document.querySelectorAll<HTMLElement>("[role=menuitemcheckbox]")];
  const item = (name: string) => items.find((i) => i.textContent?.includes(name));
  expect(item("default")).toBeUndefined();
  expect(item("jazz")!.getAttribute("aria-checked")).toBe("true");
  expect(item("pals")!.getAttribute("aria-checked")).toBe("false");
  item("pals")!.click();
  await vi.waitFor(() =>
    expect(net.requests.find((r) => r.method === "PUT")?.body).toEqual({
      groups: ["jazz", "pals"]
    })
  );
  await unmount(component);
});
