import { expect } from "@playwright/test";

import { fling } from "../support/perf/fling";
import { scenario } from "../support/perf/scenario";
import { deepFiles, FILES, FOLDERS } from "../support/scale/files";
import { test } from "../support/scale/stream";

/** How many folders of the top level are opened, and how many levels down one of them is */
const WIDE = 14;
const DEEP = 4;

const TREE = '[role=treegrid][aria-label^="Files in"]';

test("a deep tree of files mounts, opens its folders and flings", async ({ page }) => {
  await deepFiles(page);
  await scenario(page, "files mount", async (probe) => {
    await probe.load("mount", { rows: `${TREE} [role=rowgroup] [role=row]` }, "./#/system/files");
  });
  const tree = page.locator(TREE);
  await tree.focus();
  const press = async (key: string, times: number) => {
    for (let n = 0; n < times; n++) await page.keyboard.press(key);
  };
  /** Opens the folder the keys are on, once its listing has been read. Its toggle opens it unread */
  const open = async () => {
    const lines = await tree.getAttribute("aria-rowcount");
    await page.keyboard.press("ArrowRight");
    await expect(tree).not.toHaveAttribute("aria-rowcount", lines ?? "");
  };
  // the last folders of the top level, from the bottom up so the ones above stay where they are
  await press("ArrowDown", FOLDERS);
  for (let n = 0; n < WIDE; n++) {
    await open();
    await press("ArrowUp", 1);
  }
  // then the first, and a folder inside the one before down to the fourth level. An open
  // folder lists its files before its folders
  await press("ArrowUp", FOLDERS - WIDE - 1);
  await open();
  for (let depth = 2; depth <= DEEP; depth++) {
    await press("ArrowDown", FILES + 1);
    await open();
  }
  await scenario(
    page,
    "files fling",
    async (probe) => void (await probe.frames("fling", () => fling(tree)))
  );
});
