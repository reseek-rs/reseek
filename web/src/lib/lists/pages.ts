import { formatCount, plural } from "#lib/format.js";

import type { Noun } from "./filtered";

/** A page of a paged list, from 1, and how many rows a page holds */
export type Place = { page: number; size: number };

/** The page sizes every paged list offers */
export const PAGE_SIZES = [25, 50, 100, 200];

/** The page size a list shows where the address names none */
export const PAGE_SIZE = 50;

/** The place an address holds in `page` and `per_page`: page 1 and the usual size without */
export const placeIn = (query: URLSearchParams): Place => {
  const asked = Number(query.get("per_page"));
  const page = Math.floor(Number(query.get("page")));
  return {
    page: Number.isFinite(page) && page > 1 ? page : 1,
    size: PAGE_SIZES.includes(asked) ? asked : PAGE_SIZE
  };
};

/** `query` with `place` written into it, leaving out page 1 and the usual size */
export const withPlace = (query: URLSearchParams, place: Place) => {
  const next = new URLSearchParams(query);
  if (place.page > 1) next.set("page", String(place.page));
  else next.delete("page");
  if (place.size !== PAGE_SIZE) next.set("per_page", String(place.size));
  else next.delete("per_page");
  return next;
};

/** How many pages `total` rows take at `size` a page, at least one */
export const pageCount = (total: number, size: number) => Math.max(1, Math.ceil(total / size));

/** The place at `size` rows a page whose page holds the first row `place` shows */
export const resized = (place: Place, size: number): Place => ({
  page: Math.floor(((place.page - 1) * place.size) / size) + 1,
  size
});

/** Which rows a page shows among all of them: "26–50 of 340 users" */
export const rangeText = ({ page, size }: Place, total: number, noun: Noun) => {
  const first = Math.min((page - 1) * size + 1, total);
  const last = Math.min(page * size, total);
  return `${formatCount(first)}–${formatCount(last)} of ${plural(total, ...noun)}`;
};

/**
 * The page numbers a pager shows: the first, the last, and the pages next to `page`, with a gap
 * for each run left out. A run of one page left out is shown as that page
 */
export const pagerItems = (page: number, pages: number): (number | "gap")[] => {
  const shown = new Set([1, pages, page - 1, page, page + 1]);
  const items: (number | "gap")[] = [];
  for (let n = 1; n <= pages; n++) {
    const kept = shown.has(n) || (shown.has(n - 1) && shown.has(n + 1));
    if (kept) items.push(n);
    else if (items.at(-1) !== "gap") items.push("gap");
  }
  return items;
};
