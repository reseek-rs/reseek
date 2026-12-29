import FolderOpenIcon from "@lucide/svelte/icons/folder-open";
import MessageSquareIcon from "@lucide/svelte/icons/message-square";
import SearchIcon from "@lucide/svelte/icons/search";
import UserIcon from "@lucide/svelte/icons/user";

import { api, byUser, type Schemas } from "#lib/api/client.js";
import { app } from "#lib/app.svelte.js";
import { SERVER } from "#lib/chat/notices.js";
import { DEFAULT } from "#lib/config/sections.js";
import { chatHref, href, sharesHref, userHref } from "#lib/nav.js";
import { call, type Outcome } from "#lib/request.js";
import { session } from "#lib/session.svelte.js";
import { fields } from "#lib/stored.svelte.js";
import { chosenGroups, GROUPS } from "#lib/users/groups.js";
import { users } from "#lib/users/users.svelte.js";

/**
 * What every list calls the ways to reach a user, in the order every list offers them, with their
 * icons, so a user reads the same wherever they are offered. `of` names the user, for a place
 * that shows no name of its own
 */
export const USER_ACTIONS = {
  profile: {
    label: "View profile",
    of: (name: string) => `View ${name}'s profile`,
    icon: UserIcon
  },
  message: { label: "Message", of: (name: string) => `Message ${name}`, icon: MessageSquareIcon },
  shares: {
    label: "Browse shares",
    of: (name: string) => `Browse ${name}'s shares`,
    icon: FolderOpenIcon
  },
  search: {
    label: "Search shares",
    of: (name: string) => `Search ${name}'s shares`,
    icon: SearchIcon
  }
} as const;

export type UserActionId = keyof typeof USER_ACTIONS;

/** Where the ways to reach `username` go, with the folder it was shown in when there is one */
export const links = (username: string, folder?: string) => ({
  profile: userHref(username),
  browse: sharesHref(username),
  message: chatHref(username),
  search: href(
    `/searches?user=${encodeURIComponent(username)}${folder ? `&text=${encodeURIComponent(folder)}` : ""}`
  )
});

/** Our Soulseek name: the one logged in, or the configured one while disconnected, when the state names none */
export const ownName = (): string | undefined => {
  const configured = app.option("soulseek.username");
  return app.state?.user.username ?? (typeof configured === "string" ? configured : undefined);
};

/**
 * The ways to reach `username` this session has, `only` narrowing them. Messaging and searching
 * take ReadWrite, nobody messages themselves, and `server` is no user, so it has none
 */
export const reach = (
  username: string,
  { only, folder }: { only?: UserActionId[]; folder?: string } = {}
) => {
  if (username === SERVER) return [];
  const to = links(username, folder);
  const write = session.can("ReadWrite");
  const open = {
    profile: to.profile,
    message: write && !!app.state && ownName() !== username ? to.message : null,
    shares: to.browse,
    search: write ? to.search : null
  };
  return (Object.keys(USER_ACTIONS) as UserActionId[]).flatMap((id) => {
    const href = open[id];
    return href && (!only || only.includes(id)) ? [{ id, href, ...USER_ACTIONS[id] }] : [];
  });
};

/**
 * Whether this session can make `username` a buddy or block them: it takes ReadWrite, nobody does
 * either to themselves, and `server` is no user. False until the daemon's state arrives, since
 * before it nobody can tell whether `username` is ours
 */
export const canManage = (username: string) =>
  session.can("ReadWrite") && username !== SERVER && !!app.state && ownName() !== username;

/** Whether `block` comes from the configuration, which the API cannot lift */
export const configBlocked = (block: Schemas["Block"] | null | undefined) =>
  block?.source === "config";

/** A user's profile as stored, or with `refresh` after asking the network about them */
export const profileOf = (username: string, refresh: boolean) =>
  call(() =>
    api.GET("/api/v0/users/{username}/profile", {
      params: { path: byUser(username).path, query: { ...byUser(username).query, refresh } }
    })
  );

/**
 * Makes `username` a buddy, or with `change` sets whether we are told of their presence; what
 * `change` leaves out keeps its value
 */
export const befriend = (username: string, change: Schemas["BuddyChange"] = {}) => {
  // a new buddy is one we are not told about, as the daemon makes them
  const held = users.get(username)?.buddy?.notifyPresence ?? false;
  return shown(username, { buddy: { notifyPresence: change.notifyPresence ?? held } }, () =>
    call(() =>
      api.PUT("/api/v0/users/{username}/buddy", { params: byUser(username), body: change })
    )
  );
};

/** Makes `username` a buddy, or takes them off the buddy list when `on` is false */
export const setBuddy = (username: string, on: boolean) =>
  on
    ? befriend(username)
    : shown(username, { buddy: null }, () =>
        call(() => api.DELETE("/api/v0/users/{username}/buddy", { params: byUser(username) }))
      );

/**
 * Runs a write to `username` with what it will make of them shown at once, and put back as it
 * was if the write fails
 */
export const shown = async <T>(
  username: string,
  fields: Parameters<typeof users.expect>[1],
  write: () => Promise<Outcome<T>>
): Promise<Outcome<T>> => {
  const undo = users.expect(username, fields);
  const outcome = await write();
  if (!outcome.ok) undo();
  return outcome;
};

/** The groups users can be put in, in the options in effect, by name, with their colors */
export const userGroups = (): { name: string; color: string | null }[] =>
  Object.entries(fields(app.option(GROUPS)))
    .filter(([name]) => name !== DEFAULT)
    .map(([name, group]) => {
      const color = fields(group).color;
      return { name, color: typeof color === "string" ? color : null };
    })
    .toSorted((a, b) => (a.name < b.name ? -1 : 1));

/** Puts `username` in exactly `groups`, the groups we choose for users */
export const setGroups = (username: string, groups: string[]) =>
  call(() =>
    api.PUT("/api/v0/users/{username}/groups", { params: byUser(username), body: { groups } })
  );

/**
 * Puts `username` in the groups `change` makes of those we chose for them, read from the daemon
 * when the change is made
 */
export const regroup = async (
  username: string,
  change: (held: string[]) => string[]
): Promise<Outcome<unknown>> => {
  const profile = await profileOf(username, false);
  if (!profile.ok) return profile;
  return setGroups(username, change(chosenGroups(profile.data.groups)));
};
