/**
 * Dependency names and repository URLs shared by the Discover crawl and the
 * client. A stack entry is free text ("TypeScript", "@babel/parser ^7.29.9"),
 * so both sides derive the same package name before looking up a repository.
 */

/** The package name a stack or dependency entry starts with. */
export function dependencyName(line: string): string {
  const token = line.trim().split(/\s+/)[0] ?? "";
  if (token.length === 0) return "";
  const versionAt = token.lastIndexOf("@");
  return versionAt > 0 ? token.slice(0, versionAt) : token;
}

