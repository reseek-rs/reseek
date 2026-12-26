import type { Page } from "@playwright/test";

import type { Schemas } from "../../../src/lib/api/client";
import { fakeDownloadList, transfer, userDownloads } from "../fakes.ts";
import { between, pick, seeded, sharedFile, username } from "./random.ts";
import type { FakeStream } from "./stream.ts";

type Transfer = Schemas["Transfer"];

const USERS = 100;
const ALBUMS = 5;
const TRACKS = 10;
/** One download in a hundred is moving, the first of each user's first two albums */
const moves = (album: number, track: number) => track === 0 && album < 2;

const ENDED = [
  "Completed, Succeeded",
  "Completed, Succeeded",
  "Completed, Succeeded",
  "Completed, Succeeded",
  "Completed, Errored",
  "Completed, Cancelled",
  "Queued, Remotely",
  "Queued, Locally"
] as const;

/** How often the moving downloads say how far they are, as the daemon does */
const PROGRESS_MS = 1_000;

/**
 * Answers the list of downloads with 5,000 of them from 100 users, 50 moving, and sends each
 * moving one's progress on the stream once a second. A download that reaches its end starts over,
 * so 50 move for as long as the page is open
 */
export const manyDownloads = async (page: Page, stream: FakeStream) => {
  const random = seeded(1);
  const moving: Transfer[] = [];
  const users = Array.from({ length: USERS }, (_, u) => {
    const user = username(u);
    const files = Array.from({ length: ALBUMS * TRACKS }, (_, n) => {
      const album = Math.floor(n / TRACKS);
      const track = n % TRACKS;
      const size = between(random, 8_000_000, 60_000_000);
      const name = sharedFile(user, album, track);
      if (!moves(album, track)) return transfer(name, pick(random, ENDED), size, user);
      const made: Transfer = {
        ...transfer(name, "InProgress", size, user),
        averageSpeed: between(random, 200_000, 4_000_000),
        startedAt: "2026-10-26T10:00:05Z"
      };
      moving.push(made);
      return made;
    });
    return userDownloads(user, files);
  });
  await fakeDownloadList(page, () => users);
  stream.every(PROGRESS_MS, () => {
    for (const t of moving) {
      t.averageSpeed = Math.round(t.averageSpeed * (0.8 + random() * 0.4));
      t.bytesTransferred = (t.bytesTransferred + t.averageSpeed) % t.size;
      t.percentComplete = (t.bytesTransferred / t.size) * 100;
      t.remainingTime = (t.size - t.bytesTransferred) / t.averageSpeed;
    }
    stream.send(
      "transfers",
      moving.map((data) => ({ type: "transfers.updated", data }))
    );
  });
};
