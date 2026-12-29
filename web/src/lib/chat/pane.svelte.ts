import { api, byRoom, byUser } from "#lib/api/client.js";
import {
  fromPrivate,
  fromRoom,
  type Gap,
  type Message,
  oneLine
} from "#lib/chat/messages/messages.js";
import { Keyed } from "#lib/lists/keyed.svelte.js";
import { live } from "#lib/live/live.svelte.js";
import { call, type Outcome } from "#lib/request.js";

import { chat, paneKey } from "./chat.svelte";

/** What a pane shows: the conversation with a user, or a room */
export type Target = { kind: "user"; name: string } | { kind: "room"; name: string };

/** How many messages one page of history holds */
export const PAGE = 100;

/** How many stored messages a pane at the newest keeps; older ones are read again on scrolling up */
export const KEPT = 2000;

let sent = 0;

/** How long a room message the daemon took waits for the server's echo before it shows as not sent */
export const ECHO_WAIT = 30_000;

/** How far apart the reads of a chat with messages still coming are told to the daemon, in ms */
const READ_EVERY_MS = 1_000;

/** One read of stored messages, oldest first, and whether older ones are stored */
type Page = { messages: Message[]; hasMore: boolean; gaps: Gap[] };

/** 1 for a message still being sent, which goes after the stored ones */
const sending = (m: Message) => (m.localId < 0 ? 1 : 0);

/** The stored messages by id, then those still being sent, in the order they were sent */
const byPlace = (a: Message, b: Message) =>
  sending(a) - sending(b) || Math.abs(a.localId) - Math.abs(b.localId);

/**
 * `rows` in place order, given `order` for the rows `before`. The rows keep the order they were
 * added in, new ones at the end, so the rows gone and the rows added since are found in one walk.
 * An added row goes in from the end, which places a new message at once since ids only grow; one
 * that lands among the stored messages sorts them all
 */
const placed = (before: Message[], order: Message[], rows: Message[]) => {
  const gone = new Set<Message>();
  let kept = 0;
  for (const row of before) {
    if (rows[kept] === row) kept += 1;
    else gone.add(row);
  }
  if (!gone.size && kept === rows.length) return order;
  const next = order.filter((r) => !gone.has(r));
  for (const row of rows.slice(kept)) {
    const at = next.findLastIndex((r) => byPlace(r, row) < 0) + 1;
    if (at < next.length && next[at].localId > 0) return rows.toSorted(byPlace);
    next.splice(at, 0, row);
  }
  return next;
};

/**
 * The messages of one conversation or room, oldest first: the newest page on open, older pages
 * as the list scrolls up, and new ones as frames arrive. A pane opened at a message holds the
 * pages around it instead, and reads newer pages as the list scrolls down until it reaches the
 * newest, where frames count again. Messages are kept by their id and never change once shown,
 * so the list keeps its nodes. A message we send shows at once and stays until the stored one
 * with its text arrives, which for a room is when the server echoes it; a room message with no
 * echo in time shows as not sent
 */
export class MessagePane {
  /** whose conversation or which room */
  readonly target: Target;
  /** the messages held, by id; those being sent have negative ids */
  readonly messages = new Keyed<Message>((m) => String(m.localId));
  /** the stretches of room history reseek missed */
  gaps = $state.raw<Gap[]>([]);
  /** older messages are stored than the pane holds */
  hasMore = $state(false);
  /**
   * newer messages are stored than the pane holds: it opened at an older message, so this is
   * true from the start until the pages read show otherwise
   */
  hasNewer = $state(false);
  /** counts the times the pane went back to the newest messages, which the list goes down to */
  returned = $state(0);
  /** the first page is here, or the view was emptied before it came */
  loaded = $state(false);
  /** why the last read failed, empty when it didn't */
  error = $state("");
  /** where the unread messages started when the pane opened, null when none were unread */
  unreadFrom = $state<number | null>(null);
  /**
   * a conversation's draft as stored, empty for a conversation not started; null for a room and
   * until it is read
   */
  draft = $state<string | null>(null);
  /** the message the pane opened at, null when it opened at the newest or went to them since */
  at = $state<number | null>(null);
  #self: () => string;
  /**
   * counts the times the messages held were let go for others, by going to the newest or
   * emptying the view; a page read before that belongs to what was let go and is dropped
   */
  #view = 0;

  /** the rows and their order as `ordered` last worked them out, which new rows are placed into */
  #placedFrom: Message[] = [];
  #placed: Message[] = [];

  /** the messages in order: the stored ones by id, then those still being sent */
  readonly ordered = $derived.by(() => {
    const rows = this.messages.rows;
    this.#placed = placed(this.#placedFrom, this.#placed, rows);
    this.#placedFrom = rows;
    return this.#placed;
  });

  constructor(target: Target, self: () => string, at: number | null = null) {
    this.target = target;
    this.#self = self;
    this.at = at;
    this.hasNewer = at !== null;
  }

  /** Follows the pane's frames; call from a component's setup, it stops with the component */
  follow() {
    const { kind, name } = this.target;
    // a history deleted here leaves nothing to show
    const key = paneKey(kind, name);
    $effect(() =>
      chat.onDeleted((deleted) => {
        if (deleted === key) this.clearView();
      })
    );
    if (kind === "user") {
      $effect(() =>
        live.on("conversations.message", ({ username, message }) => {
          if (username === name) this.#arrived(fromPrivate(message, this.#self()));
        })
      );
      // a message the server delivers again, as when it lost our acknowledgement, is unread
      // once more wherever the pane holds it
      $effect(() =>
        live.on("conversations.update", ({ conversation, redelivered }) => {
          if (conversation.username !== name || !redelivered) return;
          const { unread } = fromPrivate(redelivered, this.#self());
          this.messages.assign(String(redelivered.localId), { unread });
        })
      );
      return;
    }
    $effect(() =>
      live.on("rooms.message", ({ roomName, message }) => {
        if (roomName === name) this.#arrived(fromRoom(message));
      })
    );
    // a session that began after a gap says so; an open gap is replaced by its end. The daemon
    // sends one to each room we are in again whose history it falls in
    $effect(() =>
      live.on("rooms.gap", ({ roomName, gap }) => {
        if (roomName !== name) return;
        this.gaps = [...this.gaps.filter((g) => g.startedAt !== gap.startedAt), gap];
      })
    );
  }

  /**
   * Reads the newest page, or the pages around the message the pane opened at until they have
   * come; the first time it also finds where the unread messages start. A pane that holds
   * messages reads on from the newest it holds instead, and one whose view was emptied from the
   * newest stored at that point. A pane
   * still short of the newest messages reads nothing here: they come as the list scrolls down to
   * them
   */
  load = async () => {
    // a room's read marker comes with the joined rooms, which a pane opened by a link or a
    // reload can be quicker than; its first unread message is placed from that marker
    if (!this.loaded && this.target.kind === "room") await chat.ready();
    if (this.loaded && this.hasNewer) return;
    if (this.loaded && (this.#emptiedAt !== null || this.ordered.some((m) => m.localId > 0))) {
      return this.#reachedNewest();
    }
    const view = this.#view;
    const at = this.loaded ? null : this.at;
    const page: Outcome<Page & { hasNewer?: boolean }> =
      at === null ? await this.#page({}) : await this.#around(at);
    if (view !== this.#view) return;
    if (!page.ok) return void (this.error = page.error);
    this.error = "";
    for (const m of page.data.messages) this.#store(m);
    this.#gapsFrom(page.data.gaps);
    if (this.loaded) return;
    this.hasMore = page.data.hasMore;
    // only the pages around a message can stop short of the newest
    this.hasNewer = page.data.hasNewer ?? false;
    this.#opened();
    if (at !== null && !this.hasNewer) await this.#reachedNewest();
  };

  /**
   * The pane holds the newest messages again, so frames count from here on; this read brings
   * what arrived after the newest message held while they did not. More than a page of them
   * leaves the pane short of the newest again, to be read on as the list scrolls down
   */
  async #reachedNewest() {
    const view = this.#view;
    let newest = this.ordered.findLast((m) => m.localId > 0)?.localId ?? this.#emptiedAt ?? 0;
    if (newest === "unknown") {
      // the view was emptied short of the newest: what is stored now stays out of it
      const latest = await this.#page({});
      if (view !== this.#view) return;
      if (!latest.ok) return void (this.error = latest.error);
      newest = this.#emptiedAt = latest.data.messages.at(-1)?.localId ?? 0;
    }
    const page = await this.#page({ afterLocalId: newest });
    if (view !== this.#view) return;
    if (!page.ok) return void (this.error = page.error);
    this.error = "";
    for (const m of page.data.messages) this.#store(m);
    this.#gapsFrom(page.data.gaps);
    this.hasNewer = page.data.hasMore;
    if (!this.hasNewer) return;
    // frames stored during the read are past the messages still to read, which `newer` reads on
    // from the newest held
    const last = page.data.messages.at(-1)?.localId ?? newest;
    for (const m of this.messages.rows.filter((m) => m.localId > last)) {
      this.messages.remove(String(m.localId));
    }
  }

  /** The first messages are here: where the unread ones start, and a conversation's draft */
  #opened() {
    // what is unread lies past the pages read when newer ones remain
    if (!this.hasNewer) this.unreadFrom = this.#firstUnread();
    if (this.target.kind === "user") void this.#readConversation();
    this.loaded = true;
  }

  /**
   * Lets the oldest stored messages past the newest `KEPT` go, and the gaps before them, which
   * `older` reads again; for a list at the newest messages that the user does not hold
   */
  trim = () => {
    if (this.hasNewer) return;
    const stored = this.ordered.filter((m) => m.localId > 0);
    if (stored.length <= KEPT) return;
    const oldest = Date.parse(stored[stored.length - KEPT].timestamp);
    for (const m of stored.slice(0, -KEPT)) this.messages.remove(String(m.localId));
    this.gaps = this.gaps.filter((g) => Date.parse(g.startedAt) >= oldest);
    this.hasMore = true;
  };

  /** Reads the page before the oldest message shown */
  older = async () => {
    const oldest = this.ordered.find((m) => m.localId > 0)?.localId;
    if (oldest === undefined || !this.hasMore) return;
    const view = this.#view;
    const page = await this.#page({ beforeLocalId: oldest });
    if (view !== this.#view) return;
    if (!page.ok) return void (this.error = page.error);
    this.error = "";
    for (const m of page.data.messages) this.#store(m);
    this.#gapsFrom(page.data.gaps);
    this.hasMore = page.data.hasMore;
  };

  /** Reads the page after the newest message shown */
  newer = async () => {
    const newest = this.ordered.findLast((m) => m.localId > 0)?.localId;
    if (newest === undefined || !this.hasNewer) return;
    const view = this.#view;
    const page = await this.#page({ afterLocalId: newest });
    if (view !== this.#view) return;
    if (!page.ok) return void (this.error = page.error);
    this.error = "";
    for (const m of page.data.messages) this.#store(m);
    this.#gapsFrom(page.data.gaps);
    this.hasNewer = page.data.hasMore;
    if (!this.hasNewer) await this.#reachedNewest();
  };

  /**
   * Leaves the older messages for the newest page; before the pages around the message the pane
   * opened at are here, the newest page is the first page instead
   */
  latest = async () => {
    if (!this.hasNewer) return;
    const view = ++this.#view;
    const page = await this.#page({});
    if (view !== this.#view) return;
    if (!page.ok) return void (this.error = page.error);
    this.error = "";
    for (const m of this.messages.rows.filter((m) => m.localId > 0)) {
      this.messages.remove(String(m.localId));
    }
    this.gaps = [];
    this.at = null;
    this.hasNewer = false;
    for (const m of page.data.messages) this.#store(m);
    this.#gapsFrom(page.data.gaps);
    this.hasMore = page.data.hasMore;
    if (this.loaded) this.returned += 1;
    else this.#opened();
    await this.#reachedNewest();
  };

  /**
   * Empties the view, the stored history kept: opening the chat again shows it, and messages
   * that arrive meanwhile show as usual
   */
  clearView = () => {
    this.#view += 1;
    // what was stored when the view was emptied stays out of it. A pane at the newest knows where
    // that ends; one short of them, or still waiting for its first page, reads it on the next load
    this.#emptiedAt = this.loaded && !this.hasNewer ? this.#newestStored : "unknown";
    for (const m of this.messages.rows.filter((m) => m.localId > 0)) {
      this.messages.remove(String(m.localId));
    }
    this.gaps = [];
    this.at = null;
    this.hasMore = false;
    this.hasNewer = false;
    // emptied before the first page came: the pane is open all the same, a conversation's draft
    // read with it
    if (!this.loaded) this.#opened();
    this.unreadFrom = null;
  };

  /** Sends `text`; it shows at once, marked until the daemon has it, failed if it can't */
  send = async (text: string) => {
    // what we say goes after the newest messages, which the pane goes to first
    if (this.hasNewer) await this.latest();
    const pending: Message = {
      localId: -++sent,
      timestamp: new Date().toISOString(),
      author: this.#self(),
      self: true,
      text: this.target.kind === "user" ? oneLine(text) : text,
      mention: false,
      hidden: false,
      replayed: false,
      automatic: false,
      unread: false,
      sending: "sending"
    };
    this.#sentAfter.set(pending.localId, this.#newestStored);
    // the row the list keeps, which `#deliver` marks as the request ends
    return this.#deliver(this.messages.upsert(pending));
  };

  /** Tries a failed message again */
  retry = (message: Message) => {
    const row = this.messages.get(String(message.localId));
    if (!row) return;
    this.#unechoed.delete(row.localId);
    row.sending = "sending";
    return this.#deliver(row);
  };

  /**
   * Tells the daemon the newest messages are read: acknowledged or the read marker moved. One
   * asked for while another is on its way runs once that ends, for what arrived meanwhile
   */
  markRead = async () => {
    this.#seen = this.ordered.findLast((m) => m.localId > 0)?.localId ?? this.#seen;
    if (this.#reading) return void (this.#readAgain = true);
    this.#reading = true;
    try {
      for (;;) {
        this.#readAgain = false;
        await this.#markRead();
        if (!this.#readAgain) break;
        // a busy room is read with every message that comes: the daemon hears of it once in a
        // while, not once a message
        await new Promise((resolve) => setTimeout(resolve, READ_EVERY_MS));
      }
    } finally {
      this.#reading = false;
    }
  };

  /** the newest stored message there was when the view last had it read */
  #seen: number | undefined;

  /** a read is being told to the daemon */
  #reading = false;
  /** another read was asked for while one was on its way */
  #readAgain = false;
  /** room messages the daemon took that the server never echoed, shown as not sent */
  #unechoed = new Set<number>();
  /** the newest stored message the pane has held */
  #newestStored = 0;
  /**
   * the newest stored message when the view was last emptied, null when it never was, "unknown"
   * until it is read for a view emptied short of the newest
   */
  #emptiedAt: number | "unknown" | null = null;
  /**
   * for each message being sent, the newest stored message held when it was sent: only a stored
   * one newer than that can be it
   */
  #sentAfter = new Map<number, number>();

  async #markRead() {
    const { kind, name } = this.target;
    if (kind === "user") {
      // only what is unread as the request goes out is acknowledged by it
      const unread = this.messages.rows.filter((m) => m.unread);
      if (!chat.unreadOf(name) && !unread.length) return;
      const outcome = await chat.acknowledge(name);
      if (!outcome.ok) return;
      for (const m of unread) m.unread = false;
      return;
    }
    // read up to the newest message unless the marker is there already; the unread counts can
    // lag behind the messages shown, so they don't decide it
    const room = chat.rooms.get(name);
    // what the view had read, not what came since: the marker may go out a while after
    const newest = this.#seen;
    // a room we are not in has no marker to move
    if (room && newest !== undefined && newest > room.lastReadId) {
      await chat.markRoomRead(name, newest);
    }
  }

  async #deliver(row: Message) {
    const { kind, name } = this.target;
    const outcome: Outcome<unknown> =
      kind === "user"
        ? await call(() =>
            api.POST("/api/v0/conversations/{username}/messages", {
              params: byUser(name),
              body: { message: row.text }
            })
          )
        : await call(() =>
            api.POST("/api/v0/rooms/joined/{roomName}/messages", {
              params: byRoom(name),
              body: { message: row.text }
            })
          );
    if (!outcome.ok) {
      row.sending = "failed";
      return outcome;
    }
    // sent: the row stays, unmarked, until the stored message replaces it. A room's is stored
    // only when the server echoes it, and one that doesn't come in time shows as not sent
    row.sending = undefined;
    if (kind === "room") {
      setTimeout(() => {
        if (row.sending !== undefined || !this.messages.get(String(row.localId))) return;
        this.#unechoed.add(row.localId);
        row.sending = "failed";
      }, ECHO_WAIT);
    }
    return outcome;
  }

  /** A message from a frame, which goes on the end of a pane holding the newest messages */
  #arrived(m: Message) {
    if (!this.hasNewer) this.#store(m);
  }

  /** Reads the page ending at the message `localId` and the page after it, as one page */
  async #around(localId: number): Promise<Outcome<Page & { hasNewer: boolean }>> {
    const [upTo, after] = await Promise.all([
      this.#page({ beforeLocalId: localId + 1 }),
      this.#page({ afterLocalId: localId })
    ]);
    if (!upTo.ok) return upTo;
    if (!after.ok) return after;
    return {
      ok: true,
      data: {
        messages: [...upTo.data.messages, ...after.data.messages],
        gaps: [...upTo.data.gaps, ...after.data.gaps],
        hasMore: upTo.data.hasMore,
        hasNewer: after.data.hasMore
      }
    };
  }

  /**
   * Keeps a stored message; one of ours stored after a row still waiting for it was sent takes
   * the place of the oldest such row with the same text, or else of one whose echo was given up
   * on. A message stored before, which a reload brings again, takes no row's place
   */
  #store(m: Message) {
    this.messages.upsert(m);
    this.#newestStored = Math.max(this.#newestStored, m.localId);
    if (!m.self) return;
    const mine = (r: Message) =>
      r.localId < 0 && r.text === m.text && m.localId > (this.#sentAfter.get(r.localId) ?? 0);
    const waiting =
      this.ordered.find((r) => mine(r) && r.sending !== "failed") ??
      this.ordered.find((r) => mine(r) && this.#unechoed.has(r.localId));
    if (!waiting) return;
    this.#unechoed.delete(waiting.localId);
    this.#sentAfter.delete(waiting.localId);
    this.messages.remove(String(waiting.localId));
  }

  async #readConversation() {
    const outcome = await call(() =>
      api.GET("/api/v0/conversations/{username}", {
        params: {
          path: byUser(this.target.name).path,
          query: { ...byUser(this.target.name).query, includeMessages: false }
        }
      })
    );
    if (outcome.ok) this.draft = outcome.data.draft;
    // a conversation not started yet has nothing stored, which is no error
    else if (outcome.status === 404) this.draft = "";
    else this.error = outcome.error;
  }

  /** The first unread message: unacknowledged in a conversation, after a room's read marker */
  #firstUnread(): number | null {
    const rows = this.ordered;
    if (this.target.kind === "user") return rows.find((m) => m.unread)?.localId ?? null;
    const marker = chat.rooms.get(this.target.name)?.lastReadId;
    if (marker === undefined) return null;
    return rows.find((m) => m.localId > marker && !m.self && !m.hidden)?.localId ?? null;
  }

  #gapsFrom(gaps: Gap[]) {
    const known = new Set(this.gaps.map((g) => `${g.startedAt}|${g.endedAt}`));
    const fresh = gaps.filter((g) => !known.has(`${g.startedAt}|${g.endedAt}`));
    if (fresh.length) {
      const replaced = new Set(fresh.map((g) => g.startedAt));
      this.gaps = [...this.gaps.filter((g) => !replaced.has(g.startedAt) || g.endedAt), ...fresh];
    }
  }

  async #page(cursor: { beforeLocalId?: number; afterLocalId?: number }): Promise<Outcome<Page>> {
    const { kind, name } = this.target;
    const none = { ok: true as const, data: { messages: [], hasMore: false, gaps: [] } };
    if (kind === "user") {
      const outcome = await call(() =>
        api.GET("/api/v0/conversations/{username}/messages", {
          params: {
            path: byUser(name).path,
            query: { ...byUser(name).query, ...cursor, limit: PAGE }
          }
        })
      );
      // no conversation yet: an empty one, which the first message starts
      if (!outcome.ok && outcome.status === 404) return none;
      if (!outcome.ok) return outcome;
      const self = this.#self();
      return {
        ok: true,
        data: {
          messages: outcome.data.messages.map((m) => fromPrivate(m, self)),
          hasMore: outcome.data.hasMore,
          gaps: []
        }
      };
    }
    const params = {
      path: byRoom(name).path,
      query: { ...byRoom(name).query, ...cursor, limit: PAGE }
    };
    const outcome = chat.rooms.get(name)
      ? await call(() => api.GET("/api/v0/rooms/joined/{roomName}/messages", { params }))
      : await call(() => api.GET("/api/v0/rooms/history/{roomName}/messages", { params }));
    // a room known by name that never stored a message: an empty one, until it is joined
    if (!outcome.ok && outcome.status === 404) return none;
    if (!outcome.ok) return outcome;
    return {
      ok: true,
      data: {
        messages: outcome.data.messages.map(fromRoom),
        hasMore: outcome.data.hasMore,
        gaps: outcome.data.gaps
      }
    };
  }
}
