import type { Schemas } from "#lib/api/client.js";
import { editability, pageNotice } from "#lib/config/editability.js";
import type { ConfigView } from "#lib/config/fields.js";
import type { OptionKey } from "#lib/config/keys.js";
import { SETTINGS_LOADING } from "#lib/config/write.js";
import { fields } from "#lib/stored.svelte.js";

/** A result filter saved under a name */
export type Preset = { name: string; filter: string };

/** The option the presets are kept in, one list replaced whole */
export const PRESETS_KEY: OptionKey = "search.filter_presets";

/** The presets in the options in effect, those that can't be read left out */
export const presetsOf = (options: Schemas["OptionsDocument"]["values"] | null): Preset[] => {
  const list = fields(fields(options).search).filter_presets;
  if (!Array.isArray(list)) return [];
  return list.flatMap((entry) => {
    const { name, filter } = fields(entry);
    return typeof name === "string" && typeof filter === "string" && name.trim()
      ? [{ name, filter }]
      : [];
  });
};

/** Why presets can't be saved from here, or null when they can */
export const whyNotSaved = (
  view: ConfigView | undefined,
  administrator: boolean
): string | null => {
  if (!administrator) return "Only administrators can save presets";
  if (!view) return SETTINGS_LOADING;
  const edit = editability(view, PRESETS_KEY, "page");
  return edit.mode === "locked" ? pageNotice(view, edit) : null;
};

/** The presets with `preset` saved: in place of one of the same name, else after the others */
export const withPreset = (presets: Preset[], preset: Preset): Preset[] => {
  const at = presets.findIndex((p) => p.name === preset.name);
  return at === -1 ? [...presets, preset] : presets.with(at, preset);
};
