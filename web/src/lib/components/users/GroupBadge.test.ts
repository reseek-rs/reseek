import { flushSync, mount, unmount } from "svelte";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import type { Schemas } from "#lib/api/client.js";
import TooltipHost from "#lib/components/ui/TooltipHost.svelte";
import { hovered } from "#lib/testing/tooltip.js";

import GroupBadge from "./GroupBadge.svelte";

describe("a group chip", () => {
  let mounted: ReturnType<typeof mount>[] = [];
  beforeEach(() => void vi.useFakeTimers());
  afterEach(() => {
    for (const component of mounted) unmount(component);
    mounted = [];
    document.body.innerHTML = "";
    vi.useRealTimers();
  });

  /** The chip of a group that blocks `blockedFrom`: its sign's name and its tooltip */
  const chip = async (blockedFrom: Schemas["BlockScope"][], queue = false) => {
    const group = {
      name: "leeches",
      rules: ["manual" as const],
      defined: true,
      uploadSettings: false,
      blockedFrom
    };
    mounted.push(mount(TooltipHost, { target: document.body }));
    const target = document.body.appendChild(document.createElement("div"));
    mounted.push(mount(GroupBadge, { target, props: { group, queue } }));
    flushSync();
    return {
      sign: target.querySelector("[role=img]")?.getAttribute("aria-label") ?? null,
      tip: await hovered(() => target.querySelector<HTMLElement>("[data-label]")!)
    };
  };

  it("shows that the group blocks and names what", async () => {
    const blocks = "Blocks uploads and search results";
    expect(await chip(["uploads", "searches"])).toEqual({ sign: blocks, tip: blocks });
  });

  it("keeps the queue in the tooltip of a group that blocks", async () => {
    const { tip } = await chip(["uploads"], true);
    expect(tip).toBe("Queue: leeches\nBlocks uploads");
  });

  it("shows no sign for a group that blocks nothing", async () => {
    expect(await chip([])).toEqual({ sign: null, tip: null });
  });
});
