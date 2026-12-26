import { USERS } from "../../../demo/names.ts";

/** Numbers from 0 up to 1 that are the same on every run for the same `seed` (mulberry32) */
export const seeded = (seed: number) => {
  let state = seed;
  return () => {
    state = (state + 0x6d2b79f5) | 0;
    let t = Math.imul(state ^ (state >>> 15), 1 | state);
    t = (t + Math.imul(t ^ (t >>> 7), 61 | t)) ^ t;
    return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
  };
};

/** A whole number from `low` up to `high`, both included */
export const between = (random: () => number, low: number, high: number) =>
  low + Math.floor(random() * (high - low + 1));

/** One of `items`, which holds at least one */
export const pick = <T>(random: () => number, items: readonly [T, ...T[]]): T =>
  items[Math.floor(random() * items.length)] ?? items[0];

/** The `n`th made-up user: names of every length, each its own */
export const username = (n: number) => {
  const name = USERS[n % USERS.length] ?? "user";
  return n < USERS.length ? name : `${name}.${Math.floor(n / USERS.length)}`;
};

const pad = (n: number) => String(n).padStart(2, "0");

/** The `track`th file of the `album`th album `user` shares, as a peer writes its path */
export const sharedFile = (user: string, album: number, track: number) =>
  `@@${user}\\Music\\Artist ${pad(album % 40)}\\Album ${pad(album)}\\${pad(track + 1)} Track ${pad(track + 1)}.flac`;
