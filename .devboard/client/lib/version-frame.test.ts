import { expect, test } from "bun:test";
import { versionOf } from "./version-frame";

const baseFrame = {
  type: "versionState",
  running: "1.45.1",
  installed: "1.46.0",
  latest: "1.46.0",
  stale: true,
};

test("a version frame that names no replacement projects every field it carries", () => {
  const projection = versionOf({
    ...baseFrame,
    source: true,
    feedbackEnabled: true,
    upgradePending: true,
  });

  expect(projection).not.toBeNull();
  expect(projection?.version).toEqual({
    running: "1.45.1",
    installed: "1.46.0",
    latest: "1.46.0",
    stale: true,
    source: true,
    replacement: null,
  });
  expect(projection?.feedbackEnabled).toBe(true);
  expect(projection?.upgradePending).toBe(true);
  expect(projection?.restartRequested).toBe(false);
  expect(projection?.replacement).toBeNull();
});

test("a version frame that names a replacement exposes its failure and the restart", () => {
  const replacement = {
    running: "1.45.1",
    installed: "1.46.0",
    error: "The replacement could not start: the port was taken.",
  };

  const projection = versionOf({ ...baseFrame, restarting: true, replacement });

  expect(projection?.replacement).toEqual(replacement);
  expect(projection?.version.replacement).toEqual(replacement);
  expect(projection?.restartRequested).toBe(true);
});

test("a replacement without its own error keeps the fallback reason", () => {
  const projection = versionOf({
    ...baseFrame,
    replacement: { running: null, installed: null },
  });

  expect(projection?.replacement?.error).toBe("The replacement could not start.");
});

test("a frame that is not a version frame projects to null", () => {
  expect(versionOf({ type: "project", path: "/repo" })).toBeNull();
});
