// the pieces every filtered list shares: its toggles, their groups, the phone's sheet for them,
// the line naming what is on, and the empty list that says the filters hide everything
export { default as Chip } from "./Chip.svelte";
export { default as Empty } from "./Empty.svelte";
export { default as Group } from "./Group.svelte";
export { default as Panel } from "./Panel.svelte";
export { default as Summary } from "./Summary.svelte";
export { FILTERING } from "./tint";

/** How long after typing stops a filter's text applies */
export const FILTER_SETTLE_MS = 150;
