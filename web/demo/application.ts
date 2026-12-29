/** The daemon's state document, the options in effect and the settings view behind them */

import type { Schemas } from "../src/lib/api/client.ts";
import view from "../src/lib/config/fixtures/view.json" with { type: "json" };
import { REDACTED } from "../src/lib/config/tables.ts";
import { valueAt, withValueAt } from "../src/lib/config/values.ts";
import { REPOSITORY } from "../src/lib/shell/project.ts";
import { joinedRooms } from "./chat.ts";
import { ago, ahead, STARTED } from "./clock.ts";
import { address, BRANCH, CHILDREN, ME } from "./names.ts";
import { get, json, type Route } from "./router.ts";
import { DOWNLOADS, INCOMPLETE } from "./transfers.ts";

// the json import widens every string, which the daemon's types narrow
const VIEW = view as unknown as Schemas["ConfigView"];

const [CONFIG_FILE] = VIEW.files;

const ROOMS = joinedRooms().map((r) => r.name);

const RUNNING = "0.1.1";

/** The version the demo daemon runs, which its state document and its live stream both name */
export const VERSION: Schemas["VersionInfo"] = {
  current: RUNNING,
  full: `${RUNNING} (demo)`,
  latest: "0.1.2",
  isUpdateAvailable: true,
  isCanary: false,
  isDevelopment: false,
  latestUrl: `${REPOSITORY}/releases/tag/v0.1.2`,
  install: "docker"
};

/** The release the demo daemon's last check read, with notes long enough to be cut */
const RELEASE: Schemas["Release"] = {
  version: "0.1.2",
  url: VERSION.latestUrl,
  publishedAt: "2026-12-20T18:30:00Z",
  notes: `## Added

- Notes on a user can be written from their card
- Every time shows the exact moment on hover, in the time zone you choose
- Release notes show here before you update

## Fixed

- The file editor colors TOML, and the state and event views color JSON
- Sections that fold all open and close the same way
- A search that drew no results no longer keeps its place in the list
- Uploads to a user who went offline are retried when they return

## Changed

- \`schedules.release_check\` now waits at least an hour between checks
- The share scan reads large folders in less memory

See the [full changelog](${REPOSITORY}/compare/v0.1.1...v0.1.2).`
};

export const SHARED = [
  "/srv/music/library",
  "[vinyl rips] /srv/music/vinyl",
  "!/srv/music/library/private"
];

/**
 * Who is refused beyond the users blocked by name: names, networks, countries and a blocklist file
 */
export const BLOCK_RULES = {
  patterns: ["_leech_", "^bot\\d{3,}$"],
  networks: ["203.0.113.64/26"],
  countries: ["KP"],
  file: "/etc/reseek/blocklist.txt"
};

/** The groups made beside those of the default configuration, highest first, with what each sets */
const GROUPS: Record<
  string,
  { color: string; upload: Record<string, unknown> } & Record<string, unknown>
> = {
  friends: {
    color: "blue",
    upload: { slots: 3 },
    answers: {
      description:
        "Hi {{user}}! You have taken {{sent_to_user}} from me so far.\n\n" +
        "{{shared_files}} files to browse, {{slots}} slots, {{queue_length}} waiting.",
      picture: "/var/lib/reseek/profile/friends.jpg",
      free_slot: "yes",
      queue_length: 0
    }
  },
  jazz_heads: { color: "teal", upload: { strategy: "firstinfirstout" } },
  slow_peers: {
    color: "amber",
    upload: { speed_limit: 256, slots: 1 },
    answers: { queue_length: 40, queue_place: 40, refusal_reason: "Try again tomorrow, {{user}}" }
  },
  nordic: {
    color: "green",
    upload: { slots: 2 },
    answers: { description: "Hej! {{user}} from {{country}}", picture: "" },
    countries: ["SE", "NO", "DK", "FI"]
  },
  small_shares: {
    color: "pink",
    upload: { slots: 1 },
    countries: ["NL"],
    shares_fewer_than: { files: 5_000, directories: null }
  }
};

/** The secrets the demo sets, which only the configuration file shows */
const SECRETS: Record<string, string> = { "soulseek.password": "demo-password" };

/** The options that differ from the defaults when the demo starts, by their configuration keys */
const SET: Record<string, unknown> = {
  "soulseek.username": ME,
  "soulseek.description":
    "Mostly folk, post-rock and field recordings. Ask before taking whole discographies.",
  "soulseek.interests.liked": ["field recordings", "post-rock", "tape loops", "chamber pop"],
  "soulseek.interests.hated": ["ringtones"],
  "shares.directories": SHARED,
  "directories.downloads": DOWNLOADS,
  "directories.incomplete": INCOMPLETE,
  "relay.enabled": true,
  "rooms": ROOMS,
  "chat.highlight_words": ["lantern", "field recording"],
  "analysis.on_download": true,
  "metrics.enabled": true,
  "blocking.blocklist.enabled": true,
  "blocking.blocklist.file": BLOCK_RULES.file,
  "blocking.patterns": BLOCK_RULES.patterns,
  "blocking.networks": BLOCK_RULES.networks,
  "blocking.countries": BLOCK_RULES.countries,
  "transfers.group_order": ["privileged", "buddies", ...Object.keys(GROUPS), "leechers"],
  "transfers.groups": {
    ...(valueAt(VIEW.values, "transfers.groups") as Record<string, unknown>),
    ...Object.fromEntries(
      Object.entries(GROUPS).map(([name, group]) => [
        name,
        {
          countries: [],
          shares_fewer_than: { files: null, directories: null },
          answers: {},
          ...group,
          upload: {
            ...(valueAt(VIEW.values, "transfers.groups.default.upload") as Record<string, unknown>),
            ...group.upload
          }
        }
      ])
    )
  },
  "shares.visible_to": { "vinyl rips": ["buddies"], "live tapes": ["buddies"] }
};

/** What the demo's configuration file sets, which a save changes until the demo stops */
const inFile: Record<string, unknown> = { ...SET, ...SECRETS };

/** The runtime overrides in effect */
const overrides: Schemas["ConfigView"]["overrides"] = {};

/** How many times the options were changed, which names their revision */
let changes = 0;

/** Where the value in effect of `key` comes from */
const sourceOf = (key: string): Schemas["OptionSource"] => {
  if (key in overrides) return { layer: "runtime", ...overrides[key] };
  if (key in inFile) return { layer: "file", file: CONFIG_FILE.name };
  return VIEW.fields[key].source;
};

/** The settings view, the fixture of the default configuration with what the demo sets */
const viewNow = (): Schemas["ConfigView"] => {
  const running = Object.fromEntries(Object.entries(overrides).map(([key, o]) => [key, o.value]));
  const values = Object.entries({ ...inFile, ...running }).reduce<unknown>(
    (all, [key, value]) => withValueAt(all, key, VIEW.fields[key].secret ? REDACTED : value),
    VIEW.values
  ) as Record<string, unknown>;
  const revision = changes ? `${VIEW.revision} ${changes}` : VIEW.revision;
  return {
    ...VIEW,
    values,
    revision,
    overrides: { ...overrides },
    files: VIEW.files.map((file) => ({ ...file, revision })),
    fields: Object.fromEntries(
      Object.entries(VIEW.fields).map(([key, field]) => [key, { ...field, source: sourceOf(key) }])
    )
  };
};

let settings = viewNow();

/** A TOML key part, quoted when it is not a bare one */
const tomlKey = (part: string) => (/^[\w-]+$/.test(part) ? part : JSON.stringify(part));

const tomlValue = (value: unknown): string =>
  Array.isArray(value)
    ? `[${value.map(tomlValue).join(", ")}]`
    : typeof value === "object" && value
      ? `{ ${Object.entries(value)
          .map(([k, v]) => `${tomlKey(k)} = ${tomlValue(v)}`)
          .join(", ")} }`
      : JSON.stringify(value);

/** Every value under `key` as its own line, keyed by the table it goes in */
const leaves = (key: string[], value: unknown): [string[], string, unknown][] =>
  value !== null && typeof value === "object" && !Array.isArray(value)
    ? Object.entries(value).flatMap(([k, v]) => leaves([...key, k], v))
    : [[key.slice(0, -1), key.at(-1) ?? "", value]];

/** The demo's config.toml: what it sets, written as an operator would */
const configText = () => {
  const tables = Map.groupBy(
    Object.entries(inFile)
      .flatMap(([key, value]) => leaves(key.split("."), value))
      // TOML has no null, an unset value is left out
      .filter(([, , value]) => value !== null),
    ([table]) => table.map(tomlKey).join(".")
  );
  return [...tables]
    .toSorted(([a], [b]) => (a === "" ? -1 : b === "" ? 1 : a.localeCompare(b)))
    .map(([table, lines]) =>
      [
        ...(table ? [`[${table}]`] : []),
        ...lines.map(([, key, value]) => `${tomlKey(key)} = ${tomlValue(value)}`)
      ].join("\n")
    )
    .join("\n\n")
    .concat("\n");
};

/** The options an answer names after a change of `keys`, each by when it takes effect */
const answered = (keys: string[]): Schemas["OptionsChanged"] => {
  const taking = (apply: Schemas["Apply"]) =>
    keys.filter((key) => VIEW.fields[key].apply === apply);
  return {
    applied: taking("live"),
    reconnectRequired: taking("reconnect"),
    restartRequired: taking("restart"),
    optionsRevision: settings.revision
  };
};

/** Makes the change `change` of `keys`, which gives the options a new revision */
const changed = (keys: string[], change: () => void) => {
  change();
  changes += 1;
  settings = viewNow();
  return answered(keys);
};

/** The values a write sets, without the secrets it sends back masked to keep them */
const given = (set: Record<string, unknown> = {}) =>
  Object.entries(set).filter(([key, value]) => !(VIEW.fields[key].secret && value === REDACTED));

/** Saves options to the configuration file, or takes them out of it */
const saved = ({ set, unset = [] }: Schemas["FilePatch"]): Schemas["FileWritten"] => {
  const values = given(set);
  const keys = [...values.map(([key]) => key), ...unset];
  const outcome = changed(keys, () => {
    Object.assign(inFile, Object.fromEntries(values));
    for (const key of unset) delete inFile[key];
    // a value saved is the one in effect, so an override of it ends
    for (const key of keys) delete overrides[key];
  });
  return { ...outcome, revision: settings.files[0].revision ?? "" };
};

/** Sets runtime overrides, or ends them. The demo keeps one until it stops, whatever its expiry */
const overridden = ({ set, unset = [], expiresIn }: Schemas["OptionsPatch"]) => {
  const values = given(set);
  return changed([...values.map(([key]) => key), ...unset], () => {
    for (const [key, value] of values) {
      overrides[key] = {
        value: value as Record<string, unknown>,
        setAt: new Date().toISOString(),
        setBy: ME,
        expiresAt: null,
        untilRestart: expiresIn === "restart"
      };
    }
    for (const key of unset) delete overrides[key];
  });
};

export const options = (): Schemas["OptionsDocument"] => ({
  revision: settings.revision,
  values: settings.values
});

export const state = (): Schemas["State"] => ({
  alternativeSpeedLimits: false,
  configuration: { lastReloadAt: ago(42), lastReloadError: null },
  connectionWatchdog: {
    isEnabled: true,
    isAttemptingConnection: false,
    isLoginUnanswered: false,
    nextAttemptAt: null
  },
  directories: { downloads: DOWNLOADS, incomplete: INCOMPLETE },
  distributedNetwork: {
    branchLevel: 4,
    branchRoot: BRANCH.root,
    parent: BRANCH.parent,
    hasParent: true,
    isBranchRoot: false,
    childLimit: CHILDREN.length,
    children: CHILDREN,
    canAcceptChildren: false
  },
  health: { search: { incoming: { queueDepth: 3, latency: 41.7, dropRate: 0 } } },
  jobs: { running: 2, paused: 1, lastFailedAt: ago(95) },
  listeners: ["https://0.0.0.0:5030", "http://[::]:5031"],
  pendingReconnect: false,
  pendingRestart: false,
  process: {
    arch: "x86_64",
    os: "linux",
    pid: 48213,
    timeZone: "Europe/Berlin",
    memoryBytes: 187_400_000,
    autoAnalysisWorkers: 4
  },
  relay: {
    enabled: true,
    agents: [
      {
        name: "attic-nas",
        ipAddress: address(11),
        version: VERSION.current,
        device: "nas-01",
        connectedAt: ago(300),
        ready: true,
        sharesUpdatedAt: ago(12)
      },
      {
        name: "studio-laptop",
        ipAddress: address(29),
        version: "0.1.0",
        device: null,
        connectedAt: ago(2),
        ready: false,
        sharesUpdatedAt: null
      }
    ],
    refusedDevices: []
  },
  rooms: ROOMS,
  server: {
    address: "server.soulseek.example:2271",
    ipEndPoint: `${address(3)}:2271`,
    isConnected: true,
    isConnecting: false,
    isLoggedIn: true,
    isLoggingIn: false,
    isTransitioning: false,
    state: "Connected, LoggedIn",
    listen: {
      port: 50300,
      reachable: "yes",
      portMapping: {
        state: "mapped",
        method: "natpmp",
        externalAddress: address(7),
        externalPort: 50300,
        error: null
      }
    }
  },
  shares: {
    ready: true,
    scanning: false,
    scanPending: false,
    scanProgress: 1,
    cancelled: false,
    faulted: false,
    directories: 1_284,
    files: 18_406,
    hosts: ["attic-nas"]
  },
  startedAt: new Date(STARTED - 3 * 86_400_000 - 5 * 3_600_000).toISOString(),
  user: {
    username: ME,
    status: "Online",
    privileges: {
      isPrivileged: true,
      privilegedUntil: ahead(60 * 24 * 41),
      privilegesRemaining: 3_542_400
    },
    statistics: {
      averageSpeed: 2_412_000,
      directoryCount: 1_284,
      fileCount: 18_406,
      uploadCount: 3_917
    }
  },
  version: VERSION
});

export const applicationRoutes: Route[] = [
  get("/api/v0/application", state),
  get("/api/v0/application/version/latest", () => VERSION),
  get("/api/v0/application/release", () => RELEASE),
  get("/api/v0/application/privileges", () => state().user.privileges),
  get("/api/v0/application/data", () =>
    ["state", "transfers", "messages", "events", "shares", "users", "jobs"].map((name, i) => ({
      name,
      path: `/var/lib/reseek/${name}.db`,
      sizeBytes: 90_000 * (i + 1) ** 3,
      walSizeBytes: i % 3 === 0 ? 0 : 32_000 * (i + 2)
    }))
  ),
  get("/api/v0/server", () => state().server),
  get("/api/v0/options", options),
  get("/api/v0/options/view", () => settings),
  json("patch", "/api/v0/options", ({ body }) => overridden(body)),
  json("delete", "/api/v0/options/overrides/{key}", ({ path }) =>
    overridden({ unset: [path.key] })
  ),
  get("/api/v0/options/debug", () =>
    leaves([], settings.values)
      .map(([table, key, value]) => {
        const name = [...table, key].join(".");
        const set = Object.keys(inFile).some((k) => name === k || name.startsWith(`${k}.`));
        const source = set ? "config.toml" : "default";
        return `${name}=${JSON.stringify(value)} (${source})`;
      })
      .join("\n")
  ),
  get("/api/v0/options/file", () => ({
    name: CONFIG_FILE.name,
    path: CONFIG_FILE.path,
    revision: settings.files[0].revision,
    text: configText()
  })),
  json("post", "/api/v0/options/file/validate", () => ({ valid: true, errors: [], warnings: [] })),
  // a text replaced is not read, so it changes nothing
  json("put", "/api/v0/options/file", () => ({
    ...answered([]),
    revision: settings.files[0].revision ?? ""
  })),
  json("patch", "/api/v0/options/file", ({ body }) => saved(body))
];
