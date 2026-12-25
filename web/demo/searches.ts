/**
 * Searches in every state with the responses they found, and the wishlist. Any search, one
 * started in the demo too, finds the albums its words name, or a few others when none do
 */

import type { Schemas } from "../src/lib/api/client.ts";
import { ago } from "./clock.ts";
import { ALBUMS, type Album, COUNTRIES, extension, remotePath, trackSize, USERS } from "./names.ts";
import { get, json, type Route } from "./router.ts";

type Search = Schemas["Search"];
type SearchResponse = Schemas["SearchResponse"];

/** A number for `text`, the same for the same text */
const hash = (text: string) => [...text].reduce((h, c) => (h * 31 + c.charCodeAt(0)) >>> 0, 7);

/** The albums `text` names by any of its words, a few others when it names none */
const found = (text: string): Album[] => {
  const words = text
    .toLowerCase()
    .split(/\s+/)
    .filter((w) => w.length > 2);
  const named = ALBUMS.filter((a) =>
    words.some((w) => `${a.artist} ${a.title}`.toLowerCase().includes(w))
  );
  if (named.length) return named;
  const from = hash(text) % ALBUMS.length;
  return [0, 3, 7].map((k) => ALBUMS[(from + k) % ALBUMS.length]);
};

/** The `index`th track of `album` as `username` shares it */
export const file = (
  username: string,
  album: Album,
  index: number,
  locked = false
): Schemas["File"] => {
  const track = album.tracks[index];
  const lossless = album.format.startsWith("FLAC");
  const hiRes = album.format === "FLAC 24-96";
  const bitRate = lossless
    ? hiRes
      ? 4_608
      : 1_011 - (index % 5) * 37
    : album.format === "MP3 320"
      ? 320
      : 245;
  return {
    filename: remotePath(username, album, track),
    size: trackSize(album, track),
    code: 1,
    extension: extension(album.format),
    isLocked: locked,
    length: track.seconds,
    bitRate,
    isVariableBitRate: album.format === "MP3 V0" || album.format === "OGG",
    sampleRate: lossless ? (hiRes ? 96_000 : 44_100) : null,
    bitDepth: lossless ? (hiRes ? 24 : 16) : null,
    attributeCount: lossless ? 4 : 3,
    attributes: [
      { type: "BitRate", value: bitRate },
      { type: "Length", value: track.seconds },
      ...(lossless
        ? [
            { type: "SampleRate" as const, value: hiRes ? 96_000 : 44_100 },
            { type: "BitDepth" as const, value: hiRes ? 24 : 16 }
          ]
        : [{ type: "VariableBitRate" as const, value: album.format === "MP3 320" ? 0 : 1 }])
    ],
    suspect: null
  };
};

/** Every user's response to `text`: some whole albums, some a few tracks, some locked files */
const responsesTo = (text: string): SearchResponse[] => {
  const albums = found(text);
  const seed = hash(text);
  return Array.from({ length: 6 + (seed % 45) }, (_, i) => {
    const username = USERS[(seed + i * 7) % USERS.length];
    const album = albums[i % albums.length];
    const whole = i % 3 !== 2;
    const indexes = whole ? album.tracks.map((_, k) => k) : [i % album.tracks.length];
    const files = indexes.map((k) => file(username, album, k));
    const lockedFiles =
      (i + seed) % 7 === 5 ? [file(username, albums[(i + 1) % albums.length], 0, true)] : [];
    return {
      username,
      token: 100 + i,
      country: i % 5 === 4 ? null : COUNTRIES[(seed + i) % COUNTRIES.length],
      hasFreeUploadSlot: i % 4 !== 3,
      uploadSpeed: 40_000 + ((seed + i * 1_299_709) % 12_000_000),
      queueLength: i % 4 === 3 ? 3 + (i % 40) : 0,
      fileCount: files.length,
      files,
      lockedFileCount: lockedFiles.length,
      lockedFiles
    };
  });
};

const search = (
  n: number,
  searchText: string,
  state: Search["state"],
  rest: Partial<Search> = {}
): Search => {
  const responses = state === "Requested" || state === "Queued" ? [] : responsesTo(searchText);
  return {
    id: `3c9e2a71-6b4d-4f8a-9e1c-${String(n).padStart(12, "0")}`,
    searchText,
    token: 5000 + n,
    state,
    startedAt: ago(n * 17 + 1),
    endedAt: state.startsWith("Completed") ? ago(n * 17) : null,
    responseCount: responses.length,
    fileCount: responses.reduce((a, r) => a + r.fileCount, 0),
    lockedFileCount: responses.reduce((a, r) => a + r.lockedFileCount, 0),
    responseBytes: responses.length * 2_311,
    responses: null,
    scope: { type: "network", subjects: [] },
    ...rest
  };
};

const SEARCHES: Search[] = [
  search(0, "velvet cartography", "InProgress"),
  search(1, "vellum weir refraction flac", "Completed, TimedOut"),
  search(2, "odile marchetti nocturnes", "Completed, ResponseLimitReached"),
  search(3, "lantern hall live 24bit", "Completed, FileLimitReached"),
  search(4, "petrichor assembly", "Completed, Cancelled"),
  search(5, "tidal archive low water", "Queued"),
  search(6, "the quiet meridian", "Completed, TimedOut", {
    scope: { type: "user", subjects: [USERS[3]] }
  }),
  search(7, "brass orchard windfall", "Completed, TimedOut", {
    scope: { type: "room", subjects: ["post-rock"] }
  }),
  search(8, "shipping forecast", "Completed, Errored"),
  search(9, "copper kettle oxidise vinyl", "Completed, TimedOut"),
  search(10, "kasimir undertow", "Completed, TimedOut"),
  search(11, "sundial ferns photosynthesis", "Completed, TimedOut"),
  search(
    12,
    "yuki tanabe quartet four seasons kanazawa complete sessions remastered",
    "Completed, TimedOut"
  ),
  search(13, "bellfounders daughters", "Completed, TimedOut", {
    scope: { type: "buddies", subjects: [] }
  })
];

export const searches = () => SEARCHES;

const WISHLIST: Schemas["WishlistItem"][] = [
  "copper kettle oxidise",
  "dead reckoning choir hymns",
  "sable rook feathers gearbox",
  "harbor static lullabies flac"
].map((searchText, i) => ({
  id: `9b8a7c6d-5e4f-4321-8abc-${String(i).padStart(12, "0")}`,
  searchText,
  addedAt: ago(60 * 24 * (i + 2)),
  lastSearchedAt: i === 3 ? null : ago(10 + i * 10),
  lastSearchId: null,
  lastNewFiles: i === 0 ? 12 : 0
}));

/**
 * The searches started in the demo, by id: the one write it keeps, as the page asks for the new
 * search by its id straight after. They stay off the list, which is the same for everyone
 */
const started = new Map<string, Schemas["Search"]>();

/** The search `id`, or one finished for a search the demo has not heard of */
const byId = (id: string) =>
  SEARCHES.find((s) => s.id === id) ??
  started.get(id) ?? { ...search(20, "demo search", "Completed, TimedOut"), id };

/** Starts a search, which has found everything it will as soon as it starts */
const start = (body: Schemas["SearchRequest"]) => {
  const now = new Date().toISOString();
  const begun: Schemas["Search"] = {
    ...search(20, body.searchText, "Completed, TimedOut", {
      scope: body.scope ?? { type: "network" }
    }),
    id: body.id ?? crypto.randomUUID(),
    startedAt: now,
    endedAt: now
  };
  started.set(begun.id, begun);
  return begun;
};

export const searchRoutes: Route[] = [
  get("/api/v0/searches", searches),
  json("post", "/api/v0/searches", ({ body }) => start(body)),
  get("/api/v0/searches/{id}", ({ path }) => byId(path.id)),
  get("/api/v0/searches/{id}/responses", ({ path }) => {
    const known = byId(path.id);
    if (known.state === "Requested" || known.state === "Queued") return [];
    return responsesTo(known.searchText);
  }),
  get("/api/v0/searches/wishlist", () => WISHLIST),
  json("post", "/api/v0/searches/wishlist", ({ body }) => ({
    ...WISHLIST[0],
    id: "9b8a7c6d-5e4f-4321-8abc-ffffffffffff",
    searchText: body.searchText,
    addedAt: new Date().toISOString(),
    lastSearchedAt: null,
    lastNewFiles: 0
  }))
];
