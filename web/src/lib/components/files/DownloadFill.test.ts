import { flushSync, mount, unmount } from "svelte";
import { afterEach, describe, expect, it } from "vitest";

import { transfer } from "#lib/testing/fixtures.js";

import DownloadFill from "./DownloadFill.svelte";

describe("a download's fill behind its row", () => {
  let component: ReturnType<typeof mount> | null = null;
  afterEach(() => {
    if (component) unmount(component);
    component = null;
    document.body.innerHTML = "";
  });

  const drawn = (props: Record<string, unknown>) => {
    component = mount(DownloadFill, { target: document.body, props });
    flushSync();
    return document.body.querySelector<HTMLElement>("[aria-hidden=true]");
  };

  it("fills as far as a moving download has come", () => {
    const fill = drawn({ transfer: transfer({ state: "InProgress", percentComplete: 40 }) });
    expect(fill?.querySelector("span")?.style.width).toBe("40%");
  });

  it("shows a waiting download's empty track, unless asked not to", () => {
    const waiting = transfer({ state: "Queued, Remotely" });
    const track = drawn({ transfer: waiting });
    expect(track).not.toBeNull();
    expect(track!.querySelector("span")).toBeNull();
    unmount(component!);
    expect(drawn({ transfer: waiting, track: false })).toBeNull();
  });

  it("leaves a finished download's row plain", () => {
    expect(drawn({ transfer: transfer({ state: "Completed, Succeeded" }) })).toBeNull();
  });
});
