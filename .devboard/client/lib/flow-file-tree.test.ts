import { expect, test } from "bun:test";
import { buildFlowFileTree, flowFileStatusLetter } from "./flow-file-tree";
import type { FlowFile } from "./types";

function file(path: string, status: FlowFile["status"] = "modified"): FlowFile {
  return { path, status, insertions: 1, deletions: 0, diff: "" };
}

test("a path nests one folder row per directory at every depth", () => {
  const tree = buildFlowFileTree([file("src/lib/deep/file.ts")]);

  expect(tree.folders).toHaveLength(1);
  const src = tree.folders[0]!;
  expect(src.name).toBe("src");
  expect(src.path).toBe("src");
  expect(src.files).toHaveLength(0);

  const lib = src.folders[0]!;
  expect(lib.path).toBe("src/lib");
  const deep = lib.folders[0]!;
  expect(deep.path).toBe("src/lib/deep");
  expect(deep.files.map((leaf) => leaf.name)).toEqual(["file.ts"]);
  expect(deep.files[0]?.file.path).toBe("src/lib/deep/file.ts");
});

test("folders sort alphabetically before files at every level", () => {
  const tree = buildFlowFileTree([
    file("zeta.ts"),
    file("beta/b.ts"),
    file("alpha/z.ts"),
    file("beta/a.ts"),
    file("alpha/a.ts"),
  ]);

  expect(tree.folders.map((folder) => folder.name)).toEqual(["alpha", "beta"]);
  expect(tree.files.map((leaf) => leaf.name)).toEqual(["zeta.ts"]);
  expect(tree.folders[0]?.files.map((leaf) => leaf.name)).toEqual(["a.ts", "z.ts"]);
  expect(tree.folders[1]?.files.map((leaf) => leaf.name)).toEqual(["a.ts", "b.ts"]);
});

test("two files in one directory share that folder's one row", () => {
  const tree = buildFlowFileTree([file("src/a.ts"), file("src/b.ts")]);

  expect(tree.folders).toHaveLength(1);
  expect(tree.folders[0]?.files.map((leaf) => leaf.name)).toEqual(["a.ts", "b.ts"]);
});

test("each status maps to its one row letter", () => {
  expect(flowFileStatusLetter("modified")).toBe("M");
  expect(flowFileStatusLetter("added")).toBe("A");
  expect(flowFileStatusLetter("deleted")).toBe("D");
  expect(flowFileStatusLetter("renamed")).toBe("R");
});
