import { createServer, type IncomingMessage, type ServerResponse } from "node:http";
import type { AddressInfo } from "node:net";

import { type Page, test as base } from "@playwright/test";

import type { Schemas } from "../../../src/lib/api/client";
import { frameText } from "../../../src/lib/testing/frames.ts";
import { helloFrame } from "../fakes.ts";

export type Frame = Schemas["LiveFrame"];

/** The frames a stream that opens on a topic is sent first, by topic */
type Snapshots = Map<string, () => Frame[]>;

/** What every topic with a snapshot opens with when a scenario gives none: nothing there */
const empty = (): Snapshots =>
  new Map<string, () => Frame[]>([
    ["logs", () => [{ type: "logs.buffer", data: [] }]],
    ["activity", () => [{ type: "activity.buffer", data: [] }]],
    ["search", () => [{ type: "search.list", data: [] }]],
    ["jobs", () => [{ type: "jobs.schedules", data: [] }]],
    ["conversations", () => [{ type: "conversations.list", data: [] }]],
    ["rooms", () => [{ type: "rooms.list", data: [] }]]
  ]);

/** What both chat topics open with after their lists: nothing pinned, nothing unread */
const CHATS: Frame[] = [
  { type: "chat.pins", data: { pins: [], revision: 0 } },
  { type: "chat.unread", data: { conversations: {}, rooms: {}, total: 0, totalMentions: 0 } }
];
const opening = (topic: string, frames: Frame[]) =>
  topic === "conversations" || topic === "rooms" ? [...frames, ...CHATS] : frames;

/**
 * The event stream of a page, answered here in place of the daemon and held open, so a scenario
 * can send frames at a rate over time, which a fulfilled route, ending at once, cannot. It
 * greets as the daemon does: a stream opened from a frame resumes and is sent no snapshot
 */
export class FakeStream {
  #snapshots = empty();
  /** the open streams by their numbers, each with the topics it follows now */
  #open = new Map<number, { response: ServerResponse; topics: string[] }>();
  #streams = 0;
  #timers: ReturnType<typeof setInterval>[] = [];
  #seq = 1;
  #close: () => Promise<void>;

  private constructor(close: () => Promise<void>) {
    this.#close = close;
  }

  /**
   * Answers `page`'s event stream. The `application` and `metrics` topics open with what the
   * page's daemon says, marked connected to a server so what is offered only then shows
   */
  static async on(page: Page): Promise<FakeStream> {
    const read = async <T>(path: string): Promise<T> => {
      const response = await page.request.get(`api/v0/${path}`);
      if (!response.ok()) throw new Error(`${path} was answered ${response.status()}`);
      // the daemon's own answer to a call the schema types
      return (await response.json()) as T;
    };
    const [state, options, metrics] = await Promise.all([
      read<Schemas["State"]>("application"),
      read<Schemas["OptionsDocument"]>("options"),
      read<Schemas["TransferMetrics"]>("telemetry/transfers")
    ]);
    const server = createServer((request, response) => {
      const url = new URL(request.url ?? "/", "http://stream");
      const changed = /^\/live\/(\d+)\/topics$/.exec(url.pathname);
      if (changed) return void stream.#follow(Number(changed[1]), request, response);
      const topics = (url.searchParams.get("topics") ?? "").split(",");
      response.writeHead(200, { "Content-Type": "text/event-stream", "Cache-Control": "no-cache" });
      const resumed = request.headers["last-event-id"] !== undefined;
      const number = ++stream.#streams;
      response.write(
        helloFrame(topics, undefined, undefined, number).replace(
          '"resumed":false',
          `"resumed":${resumed}`
        )
      );
      stream.#open.set(number, { response, topics });
      if (!resumed) {
        for (const topic of topics) {
          stream.#write([response], opening(topic, stream.#snapshots.get(topic)?.() ?? []));
        }
      }
      request.on("close", () => stream.#open.delete(number));
    });
    await new Promise<void>((done) => server.listen(0, "127.0.0.1", done));
    // a server listening on a TCP port has an address of this shape
    const { port } = server.address() as AddressInfo;
    const stream = new FakeStream(async () => {
      server.closeAllConnections();
      await new Promise((done) => server.close(done));
    });
    const connected = { ...state, server: { ...state.server, state: "loggedIn" as const } };
    stream.snapshot("application", () => [
      { type: "application.state", data: connected },
      { type: "application.options", data: options }
    ]);
    stream.snapshot("metrics", () => [{ type: "metrics.update", data: metrics }]);
    // the browser asks this server instead, and takes the answer for the daemon's
    await page.route("**/api/v0/live**", (route) => {
      const { pathname, search } = new URL(route.request().url());
      const path = pathname.slice(pathname.indexOf("/api/v0/live") + "/api/v0".length);
      return route.continue({ url: `http://127.0.0.1:${port}${path}${search}` });
    });
    return stream;
  }

  /** What a stream opening on `topic` is sent first, in place of what it was before */
  snapshot(topic: string, frames: () => Frame[]) {
    this.#snapshots.set(topic, frames);
  }

  /** Sends `frames` to every open stream that follows `topic` */
  send(topic: string, frames: Frame[]) {
    const following = [...this.#open.values()].filter(({ topics }) => topics.includes(topic));
    this.#write(
      following.map(({ response }) => response),
      frames
    );
  }

  /** Calls `tick` every `ms` until the stream closes, with how many times it was called before */
  every(ms: number, tick: (n: number) => void) {
    let n = 0;
    this.#timers.push(setInterval(() => tick(n++), ms));
  }

  async close() {
    for (const timer of this.#timers) clearInterval(timer);
    await this.#close();
  }

  /**
   * Has the open stream `number` follow the topics the request names, as the daemon does: the
   * added ones with a snapshot are sent it, and the answer names the others
   */
  async #follow(number: number, request: IncomingMessage, response: ServerResponse) {
    const open = this.#open.get(number);
    if (!open) return void response.writeHead(404).end();
    const chunks: Buffer[] = [];
    for await (const chunk of request) chunks.push(chunk as Buffer);
    // the body of the one call the page makes of this path
    const { topics } = JSON.parse(Buffer.concat(chunks).toString()) as { topics: string[] };
    const added = topics.filter((topic) => !open.topics.includes(topic));
    open.topics = topics;
    const read: string[] = [];
    for (const topic of added) {
      const frames = opening(topic, this.#snapshots.get(topic)?.() ?? []);
      if (frames.length) this.#write([open.response], frames);
      else read.push(topic);
    }
    response.writeHead(200, { "Content-Type": "application/json" }).end(JSON.stringify({ read }));
  }

  #write(to: ServerResponse[], frames: Frame[]) {
    for (const frame of frames) {
      const text = frameText(this.#seq++, frame.type, frame.data);
      for (const response of to) response.write(text);
    }
  }
}

/** A test whose page's event stream is `stream`, closed when the test ends */
export const test = base.extend<{ stream: FakeStream }>({
  stream: async ({ page }, use) => {
    const stream = await FakeStream.on(page);
    await use(stream);
    await stream.close();
  }
});
