import { afterAll, afterEach, beforeAll, beforeEach, describe, expect, it, vi } from "vitest";

import type { Schemas } from "#lib/api/client.js";
import { app } from "#lib/app.svelte.js";
import { toasts } from "#lib/feedback/toast.svelte.js";
import { fakeNetwork } from "#lib/testing/network.js";
import { bus, time } from "#lib/testing/tabs.js";
import { SETTLE_MS, Tabs } from "#lib/ui/tabs.js";
import { SUMMARY_TTL_MS, users } from "#lib/users/users.svelte.js";

import type { NotifyMode } from "./modes";
import {
  type Arrival,
  arrivalMode,
  CHIME_GAP_MS,
  notifier,
  type NotifyOptions
} from "./notify.svelte";

/** this tab among the tabs of the browser, which share `channel` and read `clock` */
const browser = vi.hoisted(() => ({ tabs: null as Tabs | null }));

vi.mock("$app/navigation", () => ({ goto: vi.fn() }));
vi.mock("#lib/ui/tabs.js", async (actual) => ({
  ...(await actual<typeof import("#lib/ui/tabs.js")>()),
  browserTabs: () => browser.tabs
}));

const channel = bus();
const clock = time();
browser.tabs = new Tabs(channel(), performance.timeOrigin, clock.now);

const options: NotifyOptions = {
  onlyWhenHidden: true,
  privateMessages: "both",
  mentions: "both",
  roomMessages: "off",
  jobFinished: "both",
  uploadQueued: "off",
  buddyPresence: "both",
  scansFinished: "off",
  analysisFinished: "off",
  maintenanceFinished: "off",
  wishlistFound: "both"
};
const arrival = (fields: Partial<Arrival>): Arrival => ({
  kind: "private",
  level: "all",
  mention: false,
  muted: false,
  ...fields
});
const message = {
  localId: 1,
  id: 1,
  timestamp: "2026-10-26T10:00:00Z",
  username: "alice",
  direction: "In",
  message: "hi",
  isAcknowledged: false,
  wasReplayed: false,
  autoReply: false
} as Schemas["PrivateMessage"];
/** the directory's summary of alice, muted or not */
const directory = (muted: boolean) => {
  const net = fakeNetwork((url) =>
    url.pathname.endsWith("/users/alice/summary") ? { username: "alice", muted } : undefined
  );
  return () => net.requests.filter((r) => r.url.pathname.endsWith("/summary")).length;
};

describe("which messages notify", () => {
  it("take the mode of the message's type, and stay quiet for a muted user or a level of none", () => {
    const rooms = { ...options, roomMessages: "sound" } as const;
    const noMentions = { ...options, mentions: "off" } as const;
    const cases: [Partial<Arrival>, NotifyOptions, NotifyMode][] = [
      [{}, options, "both"],
      [{ kind: "room", level: "mentions", mention: true }, options, "both"],
      // plain room messages only in an all-messages room
      [{ kind: "room", level: "all" }, options, "off"],
      [{ kind: "room", level: "all" }, rooms, "sound"],
      [{ kind: "room", level: "mentions" }, rooms, "off"],
      [{ muted: true }, options, "off"],
      [{ level: "none" }, options, "off"],
      [{ kind: "room", mention: true }, noMentions, "off"]
    ];
    for (const [fields, given, mode] of cases) {
      expect([fields, arrivalMode(arrival(fields), given)]).toEqual([fields, mode]);
    }
  });
});

describe("what a mode delivers", () => {
  const played = vi.fn();
  const shown = vi.fn();
  const permission = notifier.permission;
  /** the clock the sound is spaced by, moved past the gap before each delivery */
  let now = 0;
  const later = () => (now += CHIME_GAP_MS);

  // the app's start has the tabs agree on the one that plays
  beforeAll(async () => {
    // signed in, with the stream refused, so the app runs from the state it reads
    fakeNetwork(
      ({ pathname }) => {
        if (pathname.endsWith("/api/v0/session")) {
          return { name: "admin", role: "Administrator", session: null };
        }
        if (pathname.endsWith("/api/v0/application")) return { user: {} };
        if (pathname.endsWith("/api/v0/options")) return { values: {}, revision: "1" };
        return { status: 429, body: { error: "Too many streams" } };
      },
      { stream: false }
    );
    const booting = app.bootstrap();
    clock.pass(SETTLE_MS);
    await booting;
    expect(app.phase).toBe("app");
    vi.unstubAllGlobals();
  });
  afterAll(() => app.signedOut());
  beforeEach(() => {
    played.mockClear();
    shown.mockClear();
    later();
    vi.spyOn(performance, "now").mockImplementation(() => now);
    vi.stubGlobal(
      "Audio",
      class {
        play = async () => played();
      }
    );
    vi.stubGlobal(
      "Notification",
      class {
        constructor(title: string) {
          shown(title);
        }
      }
    );
  });
  afterEach(() => {
    app.options = null;
    notifier.permission = permission;
    toasts.splice(0);
    users.clear();
    vi.unstubAllGlobals();
    vi.restoreAllMocks();
  });

  const MATRIX: [NotifyMode, typeof permission, boolean, boolean][] = [
    ["off", "granted", false, false],
    ["sound", "granted", true, false],
    ["desktop", "granted", false, true],
    ["both", "granted", true, true],
    ["desktop", "default", false, false],
    ["both", "denied", true, false]
  ];

  it.each(MATRIX)(
    "%s with permission %s: sound %s, desktop %s",
    async (mode, allowed, sound, desktop) => {
      notifier.permission = allowed;
      app.options = {
        chat: { notifications: { only_when_hidden: false, private_messages: mode } }
      } as never;
      directory(false);
      const expectDelivered = () => {
        expect(played).toHaveBeenCalledTimes(sound ? 1 : 0);
        expect(shown).toHaveBeenCalledTimes(desktop ? 1 : 0);
        played.mockClear();
        shown.mockClear();
        later();
      };
      notifier.other(mode, "Download finished", "a.flac from alice", "download:1", "/downloads");
      expectDelivered();
      await notifier.privateMessage("alice", message, "all", null);
      expectDelivered();
    }
  );

  it("delivers nothing while the tab is visible when only hidden tabs are notified", () => {
    notifier.permission = "granted";
    const visible = vi.spyOn(document, "visibilityState", "get").mockReturnValue("visible");
    notifier.other("both", "Download finished", "", "download:1", "/downloads");
    expect(played).not.toHaveBeenCalled();
    expect(shown).not.toHaveBeenCalled();
    visible.mockReturnValue("hidden");
    notifier.other("both", "Download finished", "", "download:1", "/downloads");
    expect(played).toHaveBeenCalledOnce();
    expect(shown).toHaveBeenCalledOnce();
    visible.mockRestore();
  });

  it("plays the sound only in the tab of the browser focused last", () => {
    app.options = { chat: { notifications: { only_when_hidden: false } } } as never;
    // another tab, opened after this one and then focused
    const end = channel();
    const other = new Tabs(end, performance.timeOrigin + 60_000, clock.now);
    other.join();
    other.connected(true);
    other.focus();
    // past its settle, in which the others rank it nothing yet
    clock.pass(SETTLE_MS);
    notifier.other("sound", "Download finished", "", "download:1", "/downloads");
    expect(played).not.toHaveBeenCalled();
    // it closes, and the sound comes back here
    other.leave();
    end.onmessage = null;
    later();
    notifier.other("sound", "Download finished", "", "download:2", "/downloads");
    expect(played).toHaveBeenCalledOnce();
  });

  it("plays a sound due while the tabs still answer once they have", () => {
    app.options = { chat: { notifications: { only_when_hidden: false } } } as never;
    vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout"] });
    // the tab asks the others again, as it does when it joins
    browser.tabs?.back();
    notifier.other("sound", "Download finished", "", "download:1", "/downloads");
    expect(played).not.toHaveBeenCalled();
    clock.pass(SETTLE_MS);
    vi.advanceTimersByTime(SETTLE_MS);
    expect(played).toHaveBeenCalledOnce();
    vi.useRealTimers();
  });

  it("plays one sound for a burst of messages", () => {
    app.options = { chat: { notifications: { only_when_hidden: false } } } as never;
    notifier.other("sound", "Download finished", "", "download:1", "/downloads");
    notifier.other("sound", "Download finished", "", "download:2", "/downloads");
    expect(played).toHaveBeenCalledOnce();
    later();
    notifier.other("sound", "Download finished", "", "download:3", "/downloads");
    expect(played).toHaveBeenCalledTimes(2);
  });
});

describe("asking for permission", () => {
  const permission = notifier.permission;
  afterEach(() => {
    notifier.permission = permission;
    vi.unstubAllGlobals();
  });

  it("takes the answer of a browser that gives it only to a callback", async () => {
    vi.stubGlobal("Notification", {
      permission: "default",
      requestPermission: (answer?: (p: NotificationPermission) => void) => {
        answer?.("granted");
        return undefined;
      }
    });
    notifier.permission = "default";
    await notifier.ask();
    expect(notifier.permission).toBe("granted");
  });
});

describe("the new message toast", () => {
  // jsdom's media elements don't play, and private messages sound by default
  beforeEach(() => {
    vi.stubGlobal(
      "Audio",
      class {
        play = async () => {};
      }
    );
  });
  afterEach(() => {
    app.options = null;
    toasts.splice(0);
    users.clear();
    vi.unstubAllGlobals();
    vi.useRealTimers();
  });

  const toasted = async (level: Schemas["NotifyLevel"], open: string | null = null) => {
    toasts.splice(0);
    await notifier.privateMessage("alice", message, level, open);
    return toasts.length;
  };

  it("follows the notification rules, with the tab's visibility set aside", async () => {
    directory(false);
    expect(await toasted("all")).toBe(1);
    expect(await toasted("all", "user:alice")).toBe(0);
    expect(await toasted("none")).toBe(0);
    app.options = { chat: { notifications: { private_messages: "off" } } } as never;
    expect(await toasted("all")).toBe(0);
    app.options = { chat: { notifications: { private_messages: "sound" } } } as never;
    expect(await toasted("all")).toBe(1);
  });

  it("reads the sender's summary first when none is held, and stays quiet for a muted one", async () => {
    const asked = directory(true);
    expect(users.get("alice")).toBeUndefined();
    expect(await toasted("all")).toBe(0);
    expect(asked()).toBe(1);
    // held now: not read again
    expect(await toasted("all")).toBe(0);
    expect(asked()).toBe(1);
  });

  it("reads a summary over a minute old again, so a mute made elsewhere holds", async () => {
    vi.useFakeTimers({ now: Date.parse("2026-10-26T10:00:00Z"), toFake: ["Date"] });
    let muted = false;
    const net = fakeNetwork((url) =>
      url.pathname.endsWith("/users/alice/summary") ? { username: "alice", muted } : undefined
    );
    expect(await toasted("all")).toBe(1);
    // muted from another browser, whose frame this tab doesn't follow
    muted = true;
    vi.setSystemTime(Date.now() + SUMMARY_TTL_MS + 1);
    expect(await toasted("all")).toBe(0);
    expect(net.requests.filter((r) => r.url.pathname.endsWith("/summary"))).toHaveLength(2);
  });
});
