/**
 * The suite's REST client for the Gitea board the harness reports to.
 */

import { giteaToken, giteaUrl, repository } from "./env.ts";

export interface GiteaIssue {
  number: number;
  title: string;
  body: string;
  state: string;
  html_url: string;
}

async function gitea(pathname: string, init: RequestInit = {}): Promise<Response> {
  return fetch(`${giteaUrl()}/api/v1${pathname}`, {
    ...init,
    headers: {
      Authorization: `token ${giteaToken()}`,
      "content-type": "application/json",
      ...(init.headers as Record<string, string> | undefined),
    },
  });
}

/** The page size one board read asks for; the forge clamps anything larger. */
const ISSUE_PAGE_SIZE = 50;

/** The most issue pages one board read walks before it stops asking. */
const ISSUE_MAX_PAGES = 100;

/**
 * Every open issue on the board the harness reports to.
 *
 * The walk reads page after page until the forge serves an empty page, so a
 * board holding more open issues than one page returns all of them rather than
 * only the newest page. A page shorter than the one asked for never ends the
 * walk: the forge clamps `limit` to its own maximum, so a short page is an
 * ordinary page. A page that adds no new number is a server that ignored
 * `page`, and it ends the walk instead of looping.
 */
export async function openIssues(): Promise<GiteaIssue[]> {
  const issues: GiteaIssue[] = [];
  const seen = new Set<number>();
  for (let page = 1; page <= ISSUE_MAX_PAGES; page += 1) {
    const response = await gitea(
      `/repos/${repository()}/issues?state=open&type=issues&limit=${ISSUE_PAGE_SIZE}&page=${page}`,
    );
    if (!response.ok) {
      throw new Error(`the board read failed (${response.status}): ${await response.text()}`);
    }
    const entries = (await response.json()) as GiteaIssue[];
    let added = 0;
    for (const issue of entries) {
      if (seen.has(issue.number)) continue;
      seen.add(issue.number);
      issues.push(issue);
      added += 1;
    }
    if (entries.length === 0 || added === 0) break;
  }
  return issues;
}

export async function readIssue(number: number): Promise<GiteaIssue> {
  const response = await gitea(`/repos/${repository()}/issues/${number}`);
  if (!response.ok) {
    throw new Error(`issue ${number} could not be read (${response.status})`);
  }
  return (await response.json()) as GiteaIssue;
}

export async function closeIssue(number: number): Promise<void> {
  const response = await gitea(`/repos/${repository()}/issues/${number}`, {
    method: "PATCH",
    body: JSON.stringify({ state: "closed" }),
  });
  if (!response.ok) {
    throw new Error(`issue ${number} could not be closed (${response.status})`);
  }
}

/** The issue number a Gitea issue URL names. */
export function issueNumber(href: string): number {
  const match = /\/(\d+)(?:[?#].*)?$/.exec(href);
  if (match === null) throw new Error(`no issue number in ${href}`);
  return Number.parseInt(match[1], 10);
}
