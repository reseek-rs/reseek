import { mount, unmount } from "svelte";
import { afterEach, expect, it, vi } from "vitest";

import { Loader } from "#lib/loader.svelte.js";
import { flush } from "#lib/testing/flush.js";
import { fakeNetwork } from "#lib/testing/network.js";

import Licenses from "./Licenses.svelte";

afterEach(() => {
  Loader.forget();
  vi.unstubAllGlobals();
  document.body.innerHTML = "";
});

it.each([
  ["dbIpLite", true],
  ["url", false],
  ["off", false]
])("the country data of %s has the link to DB-IP: %s", async (source, linked) => {
  fakeNetwork((url) =>
    url.pathname.endsWith("/users/country-database") ? { source, refreshedAt: null } : undefined
  );
  const component = mount(Licenses, {
    target: document.body,
    props: { query: new URLSearchParams(), onquery: () => {} }
  });
  await flush();
  expect(document.querySelector('a[href="https://db-ip.com"]') !== null).toBe(linked);
  await unmount(component);
});

it("keeps the link to DB-IP when the country source does not load", async () => {
  fakeNetwork((url) =>
    url.pathname.endsWith("/users/country-database") ? { status: 500 } : undefined
  );
  const component = mount(Licenses, {
    target: document.body,
    props: { query: new URLSearchParams(), onquery: () => {} }
  });
  await flush();
  expect(document.querySelector('a[href="https://db-ip.com"]')).not.toBeNull();
  await unmount(component);
});
