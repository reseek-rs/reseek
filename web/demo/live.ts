/**
 * The event stream: the hello, each topic's snapshot as the daemon sends it, then the running
 * transfers and the figures moving once a second
 */

import type { IncomingMessage, ServerResponse } from "node:http";

import { helloFrame } from "../e2e/support/fakes.ts";
import type { Schemas } from "../src/lib/api/client.ts";
import { frameText } from "../src/lib/testing/frames.ts";
import { activityBuffer } from "./activity.ts";
import { options, state, VERSION } from "./application.ts";
import { joinedRooms, conversations, pins, publicMessage, unread } from "./chat.ts";
import { schedules } from "./jobs.ts";
import { logBuffer } from "./logs.ts";
import { searches } from "./searches.ts";
import { metrics, moving } from "./transfers.ts";

type Frame = Schemas["LiveFrame"];

/** How often what is running moves */
const TICK_MS = 1_000;
/** How often a quiet stream is pinged, as the daemon does */
const PING_MS = 15_000;

/** The frames a stream opening on `topic` is sent first */
const snapshot = (topic: string): Frame[] => {
  const chats = (): Frame[] => [
    { type: "chat.pins", data: pins() },
    { type: "chat.unread", data: unread() }
  ];
  switch (topic) {
    case "application":
      return [
        { type: "application.state", data: state() },
        { type: "application.options", data: options() }
      ];
    case "logs":
      return [{ type: "logs.buffer", data: logBuffer() }];
    case "activity":
      return [{ type: "activity.buffer", data: activityBuffer() }];
    case "search":
      return [{ type: "search.list", data: searches() }];
    case "conversations":
      return [{ type: "conversations.list", data: conversations() }, ...chats()];
    case "rooms":
      return [{ type: "rooms.list", data: joinedRooms() }, ...chats()];
    case "jobs":
      return [{ type: "jobs.schedules", data: schedules() }];
    case "metrics":
      return [{ type: "metrics.update", data: metrics() }];
    default:
      return [];
  }
};

/** What changed since the last tick, the `n`th, for the topics followed */
const tick = (topics: string[], n: number): Frame[] => [
  ...(topics.includes("transfers")
    ? moving().map((data): Frame => ({ type: "transfers.updated", data }))
    : []),
  ...(topics.includes("metrics") ? [{ type: "metrics.update", data: metrics() } as Frame] : []),
  // the busy rooms say something every other second or so
  ...(topics.includes("public_rooms") && n % 3 !== 0
    ? [{ type: "rooms.public_message", data: publicMessage(n) } as Frame]
    : [])
];

/** Every frame's number, counted across streams as the daemon counts them */
let seq = 1;

/** Answers `GET /live`, holding the stream open until the page goes */
export const follow = (url: URL, request: IncomingMessage, response: ServerResponse) => {
  const topics = (url.searchParams.get("topics") || "application").split(",");
  response.writeHead(200, {
    "Content-Type": "text/event-stream",
    "Cache-Control": "no-cache",
    "Connection": "keep-alive"
  });
  const send = (frames: Frame[]) => {
    for (const frame of frames) {
      response.write(frameText(seq, frame.type, frame.data));
      seq += 1;
    }
  };
  response.write(helloFrame(topics, VERSION, new Date().toISOString()));
  send(topics.flatMap(snapshot));
  let ticks = 0;
  const ticking = setInterval(() => {
    ticks += 1;
    send(tick(topics, ticks));
  }, TICK_MS);
  const pinging = setInterval(() => response.write(": ping\n\n"), PING_MS);
  request.on("close", () => {
    clearInterval(ticking);
    clearInterval(pinging);
  });
};
