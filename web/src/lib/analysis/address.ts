import { href } from "#lib/nav.js";

import type { Target } from "./analysis";

/** A file as the address writes it, `<root>:<path>` or `download:<id>:<username>` */
const targetParam = (t: Target) =>
  t.kind === "download" ? `download:${t.id}:${t.username}` : `${t.root}:${t.path}`;

/** The file a value of the address names, null for anything else */
export const parseTarget = (text: string | null): Target | null => {
  const cut = text?.indexOf(":") ?? -1;
  if (!text || cut === -1) return null;
  const [kind, rest] = [text.slice(0, cut), text.slice(cut + 1)];
  if (kind === "download") {
    const split = rest.indexOf(":");
    if (split <= 0 || split === rest.length - 1) return null;
    return { kind, id: rest.slice(0, split), username: rest.slice(split + 1) };
  }
  if ((kind === "downloads" || kind === "incomplete") && rest) {
    return { kind: "file", root: kind, path: rest };
  }
  return null;
};

/** The link to the spectrogram screen showing `target` */
export const analysisHref = (target: Target) =>
  href(`/analysis?${new URLSearchParams({ file: targetParam(target) })}`);
