// Fails when a file under web/src makes a search box outside the kit; `pnpm lint` runs it
import { readdirSync, readFileSync } from "node:fs";
import { fileURLToPath } from "node:url";

import { searchBoxFaults } from "./check.ts";

const web = fileURLToPath(new URL("../../", import.meta.url));
const files = readdirSync(`${web}src`, { recursive: true, encoding: "utf8" })
  .map((path) => `src/${path.replaceAll("\\", "/")}`)
  .filter((path) => /\.(svelte|ts)$/.test(path) && !path.endsWith(".test.ts"));
const faults = files.flatMap((file) =>
  searchBoxFaults(file, readFileSync(`${web}${file}`, "utf8"))
);
if (faults.length) {
  process.stderr.write(`${faults.join("\n")}\n`);
  process.exit(1);
}
