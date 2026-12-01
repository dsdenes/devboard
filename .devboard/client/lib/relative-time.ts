const SECOND = 1_000;
const MINUTE = 60 * SECOND;
const HOUR = 60 * MINUTE;
const DAY = 24 * HOUR;

/**
 * Human elapsed time for an ISO timestamp, such as `3 minutes ago`. A future
 * timestamp (clock skew between the server and the browser) reads `just now`.
 */
export function relativeTime(value: string, now: number = Date.now()): string {
  const timestamp = Date.parse(value);
  if (Number.isNaN(timestamp)) return "";
  const elapsed = now - timestamp;
  if (elapsed < MINUTE) return "just now";
  if (elapsed < 2 * MINUTE) return "a minute ago";
  if (elapsed < HOUR) return `${Math.floor(elapsed / MINUTE)} minutes ago`;
  if (elapsed < 2 * HOUR) return "an hour ago";
  if (elapsed < DAY) return `${Math.floor(elapsed / HOUR)} hours ago`;
  if (elapsed < 2 * DAY) return "yesterday";
  if (elapsed < 30 * DAY) return `${Math.floor(elapsed / DAY)} days ago`;
  if (elapsed < 60 * DAY) return "a month ago";
  if (elapsed < 365 * DAY) return `${Math.floor(elapsed / (30 * DAY))} months ago`;
  return `${Math.floor(elapsed / (365 * DAY))} years ago`;
}

/**
 * Compact elapsed time for a status line, at the one-word resolution such a
 * line needs: `just now`, `12s ago`, `5m ago`, `3h ago`, `3d ago`. A future
 * timestamp (clock skew between the server and the browser) reads `just now`
 * rather than a negative duration, and one it cannot parse is named instead of
 * dropped.
 */
export function compactAge(value: string, now: number): string {
  const timestamp = Date.parse(value);
  if (Number.isNaN(timestamp)) return "at an unknown time";
  const elapsed = Math.max(0, now - timestamp);
  if (elapsed < SECOND) return "just now";
  if (elapsed < MINUTE) return `${Math.floor(elapsed / SECOND)}s ago`;
  if (elapsed < HOUR) return `${Math.floor(elapsed / MINUTE)}m ago`;
  if (elapsed < DAY) return `${Math.floor(elapsed / HOUR)}h ago`;
  return `${Math.floor(elapsed / DAY)}d ago`;
}
