import type { Page } from "@playwright/test";

import type { Schemas } from "../../../src/lib/api/client";
import { between, pick, seeded, username } from "./random.ts";
import type { FakeStream } from "./stream.ts";

type LogRecord = Schemas["LogRecord"];

/** How many records the daemon keeps to open a stream with */
const BUFFER = 500;
/** How often a new record comes */
const RECORD_EVERY_MS = 20;

const LEVELS = [
  "Debug",
  "Debug",
  "Information",
  "Information",
  "Information",
  "Warning",
  "Error"
] as const;
const CONTEXTS = [
  "reseek_downloads::task",
  "reseek_uploads::queue",
  "reseek_network::watchdog",
  "reseek::http"
] as const;

/**
 * Answers the live log with a full buffer and sends fifty new records a second on the stream, as
 * a daemon logging at `debug` with many transfers under way does
 */
export const busyLog = async (page: Page, stream: FakeStream) => {
  const random = seeded(5);
  let made = 0;
  const record = (): LogRecord => {
    made += 1;
    const user = username(between(random, 0, 400));
    return {
      context: pick(random, CONTEXTS),
      level: pick(random, LEVELS),
      message: `transfer ${made} with ${user} moved to the next state after ${between(random, 1, 900)} ms`,
      subContext: null,
      timestamp: new Date(Date.UTC(2026, 9, 27, 18, 0, 0, made * RECORD_EVERY_MS)).toISOString()
    };
  };
  const buffer = Array.from({ length: BUFFER }, record);
  stream.snapshot("logs", () => [{ type: "logs.buffer", data: buffer.slice(-BUFFER) }]);
  stream.every(RECORD_EVERY_MS, () => {
    const next = record();
    buffer.push(next);
    stream.send("logs", [{ type: "logs.record", data: next }]);
  });
  await page.route("**/api/v0/logs/live", (route) =>
    route.fulfill({ json: buffer.slice(-BUFFER) })
  );
};
