import { mount, unmount } from "svelte";
import { afterEach, describe, expect, it } from "vitest";

import Markdown from "./Markdown.svelte";

describe("Markdown someone else wrote", () => {
  let component: ReturnType<typeof mount> | null = null;
  afterEach(() => {
    if (component) unmount(component);
    component = null;
    document.body.innerHTML = "";
  });

  it("is put on the page without what could run, and its links open beside the app", () => {
    const text = [
      "## Fixed",
      "<script>window.taken = true</script>",
      '<img src="x" onerror="window.taken = true">',
      "[notes](https://example.test/notes) and [a trap](javascript:alert(1))"
    ].join("\n\n");
    component = mount(Markdown, { target: document.body, props: { text } });
    expect(document.body.querySelector("h2")?.textContent).toBe("Fixed");
    expect(document.body.querySelector("script")).toBeNull();
    expect(document.body.querySelector("img")?.hasAttribute("onerror")).toBe(false);
    const links = [...document.body.querySelectorAll("a")];
    expect(links.map((a) => a.getAttribute("href"))).toEqual(["https://example.test/notes", null]);
    expect(links[0]!.target).toBe("_blank");
    expect(links[0]!.rel).toBe("noreferrer");
  });
});
