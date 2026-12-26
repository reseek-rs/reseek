import type { Schemas } from "#lib/api/client.js";
import { fileMatches, holdsWords, parseFilters } from "#lib/files/filters.js";
import type { TreeFilter } from "#lib/tree/folders.js";

/**
 * Reads the browse filter: the search results' filter language over full paths, `ext:flac`
 * being its `type:`. A folder is kept when its name has every word and none left out, or when
 * a file directly in it is kept. Null for an empty filter
 */
export const browseFilter = (text: string): TreeFilter<Schemas["File"]> | null => {
  if (!text.trim()) return null;
  const filters = parseFilters(text);
  const item = (f: Schemas["File"]) => fileMatches(filters, f);
  return {
    item,
    folder: (node) =>
      (filters.include.length > 0 && holdsWords(filters, node.label)) || node.items.some(item)
  };
};
