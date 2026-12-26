import type { Page } from "@playwright/test";

import { listedFile, listedFolder } from "../fakes.ts";
import { between, seeded } from "./random.ts";

/** How many folders and how many files each folder of the tree holds, the folders listed first */
export const FOLDERS = 40;
export const FILES = 60;
/** How many folders deep the tree goes */
const DEPTH = 6;

const pad = (n: number) => String(n).padStart(2, "0");

/**
 * Answers the Files listings of every root with a tree six folders deep, each folder holding 40
 * folders and 60 files, made as it is read, so the whole of it is never held
 */
export const deepFiles = async (page: Page) => {
  await page.route(
    (url) => /\/api\/v0\/files\/[^/]+\/directories(\/|$)/.test(url.pathname),
    (route) => {
      const { pathname } = new URL(route.request().url());
      // a folder is named by its path in URL-safe base64, the root by nothing
      const at = Buffer.from(pathname.replace(/^.*\/directories\/?/, ""), "base64url").toString();
      const parts = at ? at.split("/") : [];
      // the same folder holds the same files on every read
      const random = seeded(parts.length * 1000 + at.length);
      const inside = (name: string) => [...parts, name].join("/");
      return route.fulfill({
        json: listedFolder(at, parts.at(-1) ?? "", {
          directories:
            parts.length < DEPTH
              ? Array.from({ length: FOLDERS }, (_, n) => {
                  const name = `Folder ${pad(n + 1)}`;
                  return listedFolder(inside(name), name);
                })
              : [],
          files: Array.from({ length: FILES }, (_, n) =>
            listedFile(inside(`${pad(n + 1)} Track.flac`), between(random, 5e6, 6e7))
          )
        })
      });
    }
  );
};
