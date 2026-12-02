/**
 * The background families the suite drives, and the labels its sidebar renders
 * for them.
 */

/** The ten background agent families, in the dashboard's registry order. */
export const FAMILIES = [
  "scout",
  "watchdog",
  "design",
  "dead-code",
  "mcp-optimizer",
  "api-standards",
  "single-responsibility",
  "consistent-naming",
  "release-train",
  "deploy-on-main",
] as const;

export type Family = (typeof FAMILIES)[number];

/** The family page's human label, as the sidebar renders it. */
export const FAMILY_LABELS: Record<Family, string> = {
  scout: "Auto Scout",
  watchdog: "Watchdog",
  design: "Design System",
  "dead-code": "Dead Code",
  "mcp-optimizer": "MCP optimizer",
  "api-standards": "API Standards",
  "single-responsibility": "Single Responsibility",
  "consistent-naming": "Consistent Naming",
  "release-train": "Release Train",
  "deploy-on-main": "Deploy on main",
};

/**
 * The families the suite starts.
 *
 * The Release Train is left out: each tick fetches the fixture's `origin` —
 * the live Gitea repository — and starts a release agent for its unreleased
 * commits, so a warm-up or a Start would run a real release from a test
 * fixture (and its stub peer's failure would reach the page and the board).
 * Deploy on main is left out for the mirror reason: a Start of the fixture's
 * own deploy family would follow the fixture's deploy instructions as soon as
 * the fixture's `main` advances. Their Start and Stop controls are covered by
 * the Rust adapter tests.
 */
export const SUITE_FAMILIES: Family[] = FAMILIES.filter(
  (family) => family !== "release-train" && family !== "deploy-on-main",
);
