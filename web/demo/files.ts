/**
 * The downloads and incomplete folders as Files lists them, built from the transfers, and the
 * shared folders of this machine and the relay agents
 */

import { createHash } from "node:crypto";

import type { Schemas } from "../src/lib/api/client.ts";
import { valueAt } from "../src/lib/config/values.ts";
import { options, SHARED } from "./application.ts";
import { ago } from "./clock.ts";
import { ALBUMS, albumFolder, trackFile, trackSize } from "./names.ts";
import { bytes, get, type Route } from "./router.ts";
import { DOWNLOADS, downloads } from "./transfers.ts";

type Folder = Schemas["FilesystemDirectory"];
type Entry = Schemas["FilesystemFile"];

/** A file under a root: its path from the root, its size and when it last changed */
type Stored = { path: string; length: number; modifiedAt: string };

/** What each root holds, every file by its path */
const ROOTS: Record<string, Stored[]> = {
  downloads: [
    ...downloads()
      .filter((t) => t.localPath)
      .map((t, i) => ({
        path: (t.localPath ?? "").slice(DOWNLOADS.length + 1),
        length: t.size,
        modifiedAt: t.endedAt ?? ago(i)
      })),
    { path: "cover-art-todo.txt", length: 412, modifiedAt: ago(600) }
  ],
  incomplete: [
    ...downloads()
      .filter((t) => t.state === "inProgress" || t.paused)
      .map((t) => ({
        path: `${t.username}/${t.filename.split(/[\\/]/).slice(-2).join("/")}.part`,
        length: t.bytesTransferred,
        modifiedAt: ago(1)
      })),
    { path: "Field Tapes/rain on the shed roof.flac", length: 48_000_000, modifiedAt: ago(40) },
    { path: "Field Tapes/harbour at 5am.flac", length: 51_100_000, modifiedAt: ago(41) }
  ]
};

const name = (path: string) => path.slice(path.lastIndexOf("/") + 1);

const listedFile = (s: Stored, under: string): Entry => ({
  name: name(s.path),
  relativePath: s.path.slice(under ? under.length + 1 : 0),
  size: s.length,
  attributes: [],
  createdAt: s.modifiedAt,
  modifiedAt: s.modifiedAt
});

/** When the newest file under `path` of `root` changed, as a folder's own time follows its files */
const newest = (root: string, path: string) =>
  (ROOTS[root] ?? [])
    .filter((s) => !path || s.path.startsWith(`${path}/`))
    .reduce((latest, s) => (s.modifiedAt > latest ? s.modifiedAt : latest), ago(60 * 24 * 3));

const listedFolder = (
  root: string,
  path: string,
  under: string,
  rest: Partial<Folder> = {}
): Folder => ({
  name: name(path) || path,
  relativePath: path.slice(under ? under.length + 1 : 0),
  attributes: ["directory"],
  createdAt: ago(60 * 24 * 3),
  modifiedAt: newest(root, path),
  directories: null,
  files: null,
  ...rest
});

/** The folder `at` of `root`, its entries one level down or, `recursive`, all of them flat */
const listing = (root: string, at: string, recursive: boolean): Folder => {
  const inside = (ROOTS[root] ?? []).filter((s) => !at || s.path.startsWith(`${at}/`));
  const rest = (s: Stored) => s.path.slice(at ? at.length + 1 : 0);
  const folders = new Set<string>();
  for (const s of inside) {
    const parts = rest(s).split("/").slice(0, -1);
    const depth = recursive ? parts.length : Math.min(parts.length, 1);
    for (let d = 1; d <= depth; d++)
      folders.add([at, ...parts.slice(0, d)].filter(Boolean).join("/"));
  }
  const files = inside.filter((s) => recursive || !rest(s).includes("/"));
  return listedFolder(root, at, at, {
    name: name(at) || root,
    relativePath: "",
    directories: [...folders].sort().map((f) => listedFolder(root, f, at)),
    files: files.map((s) => listedFile(s, at))
  });
};

const shareId = (remotePath: string) =>
  createHash("sha1").update(remotePath).digest("hex").toUpperCase();

/** A share without who sees it, which the options say */
type Listed = Omit<Schemas["Share"], "visibleTo">;

const share = (raw: string, host: string, rest: Partial<Listed> = {}): Listed => {
  const excluded = raw.startsWith("!");
  const aliased = /^\[([^\]]+)\]\s*(.*)$/.exec(raw);
  const localPath = excluded ? raw.slice(1) : aliased ? aliased[2] : raw;
  const alias = aliased ? aliased[1] : name(localPath);
  return {
    id: shareId(`${host}:${alias}`),
    raw,
    localPath,
    alias,
    remotePath: alias,
    isExcluded: excluded,
    derivedFrom: null,
    directories: excluded ? null : 640 + raw.length * 3,
    files: excluded ? null : 9_100 + raw.length * 41,
    ...rest
  };
};

const SHARES: Record<string, Listed[]> = {
  "local": [
    ...SHARED.map((raw) => share(raw, "local")),
    share(DOWNLOADS, "local", {
      derivedFrom: "shares.share_downloads",
      alias: "downloads",
      remotePath: "downloads"
    })
  ],
  "attic-nas": [
    share("/volume1/music", "attic-nas"),
    share("[live tapes] /volume1/tapes", "attic-nas")
  ]
};

/** The shares, each seen by the groups `shares.visible_to` lists for it now */
const shares = (): Schemas["SharesByHost"] => {
  const visibleTo = (valueAt(options().values, "shares.visible_to") ?? {}) as Record<
    string,
    string[]
  >;
  return Object.fromEntries(
    Object.entries(SHARES).map(([host, list]) => [
      host,
      list.map((share) => ({ ...share, visibleTo: visibleTo[share.alias] ?? null }))
    ])
  );
};

/** What a share holds, as the network sees it */
const contents = (): Schemas["Directory"][] =>
  ALBUMS.slice(0, 8).map((album) => ({
    name: `library\\${album.artist}\\${albumFolder(album)}`,
    fileCount: album.tracks.length,
    files: album.tracks.map((t) => ({
      filename: trackFile(album, t),
      size: trackSize(album, t),
      code: 1,
      extension: trackFile(album, t).split(".").pop() ?? "",
      isLocked: false,
      attributeCount: 0,
      attributes: []
    }))
  }));

const FOLDERS = ["music", "podcasts", "audiobooks", "backup", "vinyl", "tapes"];

/**
 * A zip of empty files under `names`, as the demo has no bytes to put in them. A stored entry of
 * no length needs no checksum, so each is its headers and its name
 */
const emptyZip = (entries: { name: string; modifiedAt: string }[]) => {
  const utf8 = 0x0800;
  const locals: Buffer[] = [];
  const centrals: Buffer[] = [];
  let offset = 0;
  for (const entry of entries) {
    const name = Buffer.from(entry.name);
    const at = new Date(entry.modifiedAt);
    // zip keeps local time to two seconds, years from 1980
    const time = (at.getHours() << 11) | (at.getMinutes() << 5) | (at.getSeconds() >> 1);
    const date = ((at.getFullYear() - 1980) << 9) | ((at.getMonth() + 1) << 5) | at.getDate();
    const local = Buffer.alloc(30);
    local.writeUInt32LE(0x04034b50, 0);
    local.writeUInt16LE(20, 4);
    local.writeUInt16LE(utf8, 6);
    local.writeUInt16LE(time, 10);
    local.writeUInt16LE(date, 12);
    local.writeUInt16LE(name.length, 26);
    const central = Buffer.alloc(46);
    central.writeUInt32LE(0x02014b50, 0);
    central.writeUInt16LE(20, 4);
    central.writeUInt16LE(20, 6);
    central.writeUInt16LE(utf8, 8);
    central.writeUInt16LE(time, 12);
    central.writeUInt16LE(date, 14);
    central.writeUInt16LE(name.length, 28);
    central.writeUInt32LE(offset, 42);
    locals.push(local, name);
    centrals.push(central, name);
    offset += local.length + name.length;
  }
  const directory = Buffer.concat(centrals);
  const end = Buffer.alloc(22);
  end.writeUInt32LE(0x06054b50, 0);
  end.writeUInt16LE(entries.length, 8);
  end.writeUInt16LE(entries.length, 10);
  end.writeUInt32LE(directory.length, 12);
  end.writeUInt32LE(offset, 16);
  return new Uint8Array(Buffer.concat([...locals, directory, end]));
};

/** The files under the folder `at` of `root`, named from the folder */
const under = (root: string, at: string) =>
  (ROOTS[root] ?? [])
    .filter((f) => f.path.startsWith(`${at}/`))
    .map((f) => ({ name: f.path.slice(at.length + 1), modifiedAt: f.modifiedAt }));

export const fileRoutes: Route[] = [
  bytes(
    "get",
    "/api/v0/files/{root}/directories/{path}/archive",
    ({ path }) => ({
      type: "application/zip",
      body: emptyZip(under(path.root, Buffer.from(path.path, "base64url").toString("utf8")))
    }),
    ({ path, query }) => {
      const at = Buffer.from(path.path, "base64url").toString("utf8");
      const named = (query.get("name") ?? name(at)).replaceAll(/["\\\p{Cc}]/gu, "_");
      return { "Content-Disposition": `attachment; filename="${named}.zip"` };
    }
  ),
  get("/api/v0/files/{root}/directories", ({ path, query }) =>
    listing(path.root, "", query.get("recursive") === "true")
  ),
  get("/api/v0/files/{root}/directories/{path}", ({ path, query }) =>
    listing(
      path.root,
      Buffer.from(path.path, "base64url").toString("utf8"),
      query.get("recursive") === "true"
    )
  ),
  get("/api/v0/shares", () => shares()),
  get("/api/v0/shares/{id}/contents", contents),
  get("/api/v0/shares/folders", ({ query }) => {
    const at = query.get("path") ?? "/srv";
    return {
      path: at,
      truncated: false,
      folders: FOLDERS.map((f) => ({ name: f, path: `${at.replace(/\/$/, "")}/${f}` }))
    };
  })
];
