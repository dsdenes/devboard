import type { WorkspaceTab } from "./layout.svelte";
import { issues } from "./issues.svelte";

/**
 * The issue's name on every agent surface. The open-issues queue drops an
 * issue as soon as it closes, and a run that closed its own issue is still
 * finishing after that: the title its record kept names the row instead of
 * a bare `Issue <number>` placeholder.
 */
export function issueTitle(number: number): string {
  return agentTitle(number) ?? `Issue ${number}`;
}

/**
 * The tracker's own title, or null when the read supplied none. The overview
 * row never draws the `Issue <n>` fallback, because it repeats the row's own
 * issue number; a titleless read keeps the strip and names the issue in the
 * select control's accessible name instead.
 */
export function trackerTitle(number: number): string | null {
  const title = issues.queue.find((issue) => issue.number === number)?.title?.trim();
  return title === undefined || title.length === 0 ? null : title;
}

/**
 * The name a live run's issue keeps: the tracker's own while the open queue
 * lists it, else the title the run started with. The queue drops an issue the
 * moment it closes, and a run that closed its own issue is still finishing,
 * so the agent's record is what keeps the row from going titleless.
 */
export function agentTitle(number: number): string | null {
  const tracker = trackerTitle(number);
  if (tracker !== null) return tracker;
  const carried = issues.agents.find((agent) => agent.issueNumber === number)?.title?.trim();
  return carried === undefined || carried.length === 0 ? null : carried;
}

export function issueUrl(number: number): string {
  return issues.queue.find((issue) => issue.number === number)?.url ?? "";
}

export function startedClock(startedAt: string): string {
  const start = new Date(startedAt);
  if (Number.isNaN(start.getTime())) return startedAt;
  return start.toLocaleTimeString([], {
    hour: "2-digit",
    minute: "2-digit",
    second: "2-digit",
    hour12: false,
  });
}

/** Opens the focused-agent page for one run, named by its issue. */
export function openAgent(
  openTab: ((tab: WorkspaceTab) => void) | undefined,
  runId: string,
  issueNumber: number,
): void {
  openTab?.({
    id: `agent:${runId}`,
    kind: "agent",
    resourceId: runId,
    title: `#${issueNumber} ${issueTitle(issueNumber)}`,
  });
}
