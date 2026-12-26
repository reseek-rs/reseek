/// <reference types="vitest/config" />
import adapter from "@sveltejs/adapter-static";
import { sveltekit } from "@sveltejs/kit/vite";
import tailwindcss from "@tailwindcss/vite";
import { defineConfig } from "vite";

import { bundledPackages } from "./scripts/licenses/bundled.ts";

// `just licenses` names the file the bundled npm packages are written to
const licenses = process.env.RESEEK_WEB_LICENSES;

export default defineConfig(async ({ command, mode }) => {
  // `vite dev --mode demo` answers the API from web/demo instead of a daemon, and so does
  // `vite preview --mode demo` for the built UI. Loaded only then, so a build or a test never
  // evaluates the fixtures
  const demoing = command === "serve" && mode === "demo";
  const demo = demoing ? (await import("./demo/plugin.ts")).demo() : [];
  return {
    plugins: [
      tailwindcss(),
      // the hash router keeps every screen under one index.html, so one build works under any URL
      // base the daemon is given
      sveltekit({
        adapter: adapter(),
        router: { type: "hash" },
        compilerOptions: { runes: true }
      }),
      licenses ? bundledPackages(licenses) : [],
      demo
    ],
    // `just web-perf` builds with source maps, so a profile names the functions of the source
    build: {
      sourcemap: !!process.env.PERF,
      rolldownOptions: {
        output: {
          // code several screens share is cut by which screens use it, which left a hundred files
          // of an icon or a helper each. Those are merged into the nearest larger one, so a
          // screen asks for a few files, at the cost of some code it does not run. A merged file
          // and the one it came from can need each other, and a module that runs code as it
          // loads then finds the other half not there yet: the order of the source is kept
          strictExecutionOrder: true,
          codeSplitting: {
            groups: [
              {
                name: "shared",
                minShareCount: 2,
                entriesAware: true,
                entriesAwareMergeThreshold: 50_000
              }
            ]
          }
        }
      }
    },
    // the svelte client build, which component tests mount into jsdom
    resolve: process.env.VITEST ? { conditions: ["browser"] } : undefined,
    test: {
      include: ["src/**/*.test.ts", "scripts/**/*.test.ts"],
      environment: "jsdom",
      setupFiles: ["src/lib/testing/setup.ts"]
    },
    server: {
      // same origin as the dev UI, so the session cookie and the event stream work without CORS
      proxy: demoing
        ? undefined
        : { "/api": { target: process.env.RESEEK_API ?? "http://localhost:5030" } }
    }
  };
});
