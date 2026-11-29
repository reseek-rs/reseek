import { defineConfig } from "@playwright/test";

import { launchOptions } from "./e2e/support/browser";
import { session } from "./e2e/support/session";

/**
 * The worker this file is loaded in. The global setup starts a daemon for each worker and puts
 * their ports in E2E_PORTS, which the workers find as they load this file again; the runner
 * reads it before then, and its URLs go unused
 */
const worker = Number(process.env.TEST_PARALLEL_INDEX ?? 0);
const port = process.env.E2E_PORTS?.split(",")[worker];

/** The worker's daemon on localhost, where the tests start logged in */
const local = {
  baseURL: `http://127.0.0.1:${port}/reseek/`,
  launchOptions,
  storageState: session(worker)
};

export default defineConfig({
  testDir: "e2e",
  testMatch: "**/*.e2e.ts",
  retries: 0,
  // each worker, half as many as there are cores, has a daemon of its own, so a test's changes
  // reach only the tests after it there
  workers: "50%",
  projects: [
    {
      name: "localhost",
      testIgnore: "**/insecure.e2e.ts",
      use: local
    },
    {
      // the frame-rate benchmarks, which `pnpm perf` runs and `pnpm e2e` leaves out
      name: "perf",
      testMatch: "**/*.perf.ts",
      use: local
    },
    {
      // plain http on a name that is not localhost, as on a LAN address, is no secure context.
      // the session cookie is 127.0.0.1's, so these log in through the form
      name: "insecure",
      testMatch: "**/insecure.e2e.ts",
      use: {
        baseURL: `http://reseek.test:${port}/reseek/`,
        launchOptions: {
          ...launchOptions,
          args: ["--host-resolver-rules=MAP reseek.test 127.0.0.1"]
        }
      }
    }
  ],
  globalSetup: "./e2e/support/daemon.ts"
});
