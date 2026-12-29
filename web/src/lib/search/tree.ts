import { type FolderNode, treeAt } from "#lib/tree/folders.js";

import { type Result, type ResultFile, resultFiles, type SearchFile } from "./results";

/** A file of a response, with whose it is and the response it came in */
export type TreeFile = ResultFile & { owner: string; result: string };

/** A user's line with its files' folders under it, and the files a peer sent with no folder */
const userTree = ({ key, response }: Result): FolderNode<TreeFile> =>
  treeAt(
    { key: `user:${key}`, path: response.username, label: response.username },
    resultFiles(response).map((f) => ({ ...f, owner: response.username, result: key })),
    (f) => f.filename,
    (f) => f.size,
    (f) => f.locked,
    key
  );

const sameFiles = (a: SearchFile[], b: SearchFile[]) =>
  a.length === b.length && a.every((file, i) => file === b[i]);

/**
 * Makes the tree layout's lines for the users of the results shown: each response a line for its
 * user, keyed `user:` and the result's key, as `userTree` makes it. Make one per list and give
 * it each fresh view: a response whose files are the ones it had the last time keeps its tree, so
 * a flush of new responses builds only theirs. A filter makes a response anew each time with the
 * files it had, which is why the files are compared and not the response
 */
export const resultTrees = () => {
  type Built = { files: SearchFile[]; locked: SearchFile[]; tree: FolderNode<TreeFile> };
  let built = new Map<string, Built>();
  return (view: Result[]): FolderNode<TreeFile>[] => {
    const next = new Map<string, Built>();
    for (const result of view) {
      const { files, lockedFiles: locked } = result.response;
      const had = built.get(result.key);
      const kept = had && sameFiles(had.files, files) && sameFiles(had.locked, locked);
      next.set(result.key, kept ? had : { files, locked, tree: userTree(result) });
    }
    built = next;
    return view.map((result) => next.get(result.key)!.tree);
  };
};
