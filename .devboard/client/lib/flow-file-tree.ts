import type { FlowFile } from "./types";

/** One changed file at the leaf of its directory tree. */
export interface FlowFileTreeLeaf {
  name: string;
  file: FlowFile;
}

/** One directory of a changed path, with the folders and files it holds. */
export interface FlowFileTreeFolder {
  name: string;
  /** The path from the repository root to this folder. */
  path: string;
  folders: FlowFileTreeFolder[];
  files: FlowFileTreeLeaf[];
}

const LETTERS: Record<FlowFile["status"], string> = {
  modified: "M",
  added: "A",
  deleted: "D",
  renamed: "R",
};

/** The one status letter a file row shows. */
export function flowFileStatusLetter(status: FlowFile["status"]): string {
  return LETTERS[status];
}

function byName(left: { name: string }, right: { name: string }): number {
  if (left.name < right.name) return -1;
  if (left.name > right.name) return 1;
  return 0;
}

function sortFolder(folder: FlowFileTreeFolder): void {
  folder.folders.sort(byName);
  folder.files.sort(byName);
  for (const child of folder.folders) sortFolder(child);
}

/**
 * Builds the changed files' directory tree: one row per directory of every
 * path, at every depth, with directories ordered before files at each level.
 * A directory holds a row only because a file lives beneath it, so an empty
 * directory is never rendered.
 */
export function buildFlowFileTree(files: FlowFile[]): FlowFileTreeFolder {
  const root: FlowFileTreeFolder = { name: "", path: "", folders: [], files: [] };
  for (const file of files) {
    const segments = file.path.split("/").filter((segment) => segment.length > 0);
    if (segments.length === 0) continue;
    const name = segments[segments.length - 1] ?? file.path;
    let folder = root;
    for (const segment of segments.slice(0, -1)) {
      let child = folder.folders.find((entry) => entry.name === segment);
      if (child === undefined) {
        child = {
          name: segment,
          path: folder.path.length === 0 ? segment : `${folder.path}/${segment}`,
          folders: [],
          files: [],
        };
        folder.folders.push(child);
      }
      folder = child;
    }
    folder.files.push({ name, file });
  }
  sortFolder(root);
  return root;
}
