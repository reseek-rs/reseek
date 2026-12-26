import { goto } from "$app/navigation";
import { navigating, page } from "$app/state";
import { untrack } from "svelte";

import { href, route } from "#lib/nav.js";

import { analysisHref, parseTarget } from "./address";
import { type Target, targetKey } from "./analysis";

/** The file on show; its name is null until something says it, as for a file named by a link */
type Shown = { target: Target; name: string | null };

/** A screen's address with its query written one way, so two spellings of it compare equal */
const addressOf = (url: { hash: string }) => {
  const { path, query } = route(url);
  return `${path}?${query}`;
};

/**
 * The file the spectrogram screen shows in this tab. The address says which: this follows it, and
 * opening a file goes to it
 */
class Viewer {
  file = $state.raw<Shown | null>(null);

  /**
   * Takes the file the address names. The file is read untracked, so an effect that follows the
   * address runs again only when the address changes
   */
  follow(query: URLSearchParams) {
    const named = parseTarget(query.get("file"));
    const held = untrack(() => this.file);
    if (!named) this.file = null;
    else if (!held || targetKey(held.target) !== targetKey(named)) {
      this.file = { target: named, name: null };
    }
  }

  /**
   * Shows a file from a list. A move still on its way counts as the address, so a second press
   * before it lands adds no second step for Back
   */
  open = (target: Target, name: string) => {
    this.file = { target, name };
    const to = analysisHref(target);
    if (addressOf({ hash: to }) === addressOf(navigating.to?.url ?? page.url)) return;
    // kept over a reload, so Back still knows a list is the step before
    void goto(to, { state: { fromList: true }, persistState: true });
  };

  /**
   * Returns to the list the file was opened from. A file a link named came from no list here, so
   * Back goes to the one it is listed in
   */
  back() {
    if (page.state.fromList) return history.back();
    const list = this.file?.target.kind === "file" ? "/system/files" : "/downloads";
    void goto(href(list));
  }
}

export const shown = new Viewer();
