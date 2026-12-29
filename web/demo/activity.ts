/** What other users did with us lately: browses, searches that found our files, queued uploads */

import type { Schemas } from "../src/lib/api/client.ts";
import { ago } from "./clock.ts";
import { ALBUMS, ME, remotePath, USERS } from "./names.ts";
import { get, type Route } from "./router.ts";

type Kind = Schemas["ActivityKind"];

const QUERIES = [
  "vellum weir refraction",
  "field recording rain",
  "odile marchetti",
  "post rock flac",
  "lantern hall live",
  "copper kettle lullaby"
];

const kind = (i: number): Kind => {
  const album = ALBUMS[i % ALBUMS.length];
  const track = album.tracks[i % album.tracks.length];
  const filename = remotePath(ME, album, track);
  switch (i % 7) {
    case 0:
      return { type: "browse" };
    case 1:
      return { type: "profile" };
    case 2:
      return { type: "search", query: QUERIES[i % QUERIES.length], results: 3 + (i % 40) };
    case 3:
      return { type: "queued", filename, files: 1 + (i % 12) };
    case 4:
      return { type: "uploadStarted", filename, size: 9_000_000 + i * 131_071 };
    case 5:
      return {
        type: "uploadEnded",
        filename,
        bytes: 9_000_000 + i * 131_071,
        state: i % 3 === 0 ? "canceled" : "succeeded"
      };
    default:
      return {
        type: "privateRoom",
        roomName: "lossless only",
        change: i % 2 ? "added" : "operator"
      };
  }
};

/** The activity log's entries, oldest first */
export const activityBuffer = (): Schemas["ActivityEntry"][] =>
  Array.from({ length: 90 }, (_, i) => ({
    id: i + 1,
    at: ago((90 - i) * 3),
    username: USERS[(i * 11) % USERS.length],
    kind: kind(i)
  }));

export const activityRoutes: Route[] = [get("/api/v0/activity", activityBuffer)];
