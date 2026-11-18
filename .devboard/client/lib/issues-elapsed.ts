/**
 * How long an agent has been running, worded once. The Overview row and the
 * Agents card meta both read this, so the hour rollover, the minute count
 * inside an hour, and the dropped zero second are decided in one place; two
 * copies of this rule already printed `2h 5m` beside `125m 0s` for the same
 * run.
 *
 * `compact` is the glanceable row value (`12s`, `7m`, `2h 5m`); `precise` is
 * the card meta (`12s`, `1m 30s`, `2h 5m 10s`). Seconds floor rather than
 * round, so a run 59,999 ms old has not finished its sixtieth second and
 * still reads `59s`.
 */
export type ElapsedGranularity = "compact" | "precise";

/** The one wording of a run's age, shared by every surface that shows it. */
export function elapsedLabel(
  startedAt: string,
  now: number,
  granularity: ElapsedGranularity,
): string {
  const start = Date.parse(startedAt);
  // A `startedAt` the tracker did not write as a date renders verbatim.
  if (!Number.isFinite(start)) return startedAt;
  const seconds = Math.max(0, Math.floor((now - start) / 1000));
  if (seconds < 60) return `${seconds}s`;
  const minutes = Math.floor(seconds / 60);
  if (minutes < 60) {
    const rest = seconds % 60;
    return granularity === "precise" && rest !== 0 ? `${minutes}m ${rest}s` : `${minutes}m`;
  }
  const hours = Math.floor(minutes / 60);
  const rest = seconds % 60;
  return granularity === "precise" && rest !== 0
    ? `${hours}h ${minutes % 60}m ${rest}s`
    : `${hours}h ${minutes % 60}m`;
}
