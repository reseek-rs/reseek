import { goto } from "$app/navigation";
import { flushSync, mount, unmount } from "svelte";
import { expect, it, vi } from "vitest";

import Page from "./+page.svelte";

vi.mock("$app/navigation", () => ({ goto: vi.fn() }));
vi.mock("$app/state", () => ({
  page: { params: { username: "server" }, url: new URL("http://host/#/users/server") }
}));

it("sends the server's name to its notices, which have no profile", () => {
  const target = document.body.appendChild(document.createElement("div"));
  const page = mount(Page, { target });
  flushSync();
  expect(goto).toHaveBeenCalledWith("#/chat/server", { replace: true });
  expect(target.textContent).toBe("");
  unmount(page);
  target.remove();
});
