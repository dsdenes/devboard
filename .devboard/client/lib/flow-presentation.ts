/**
 * The Flow mode's operator-facing formatting. Every function here is pure over
 * the state its surface already reads, so a display budget or link rule change
 * touches this module alone and the store keeps mirroring frames.
 */

import type { FlowPr } from "./types";

/** The verification output the panel shows, trimmed to its last 2000 characters. */
export function outputTail(output: string): string {
  return output.length > 2000 ? `…${output.slice(-2000)}` : output;
}

/** Whether a pull request URL may become a link. */
export function isHttpUrl(url: string): boolean {
  return url.startsWith("https://") || url.startsWith("http://");
}

export function checkTone(pr: FlowPr): "success" | "error" | "warning" {
  if (pr.checks === "passed") return "success";
  if (pr.checks === "failed" || pr.mergeable === "conflicting") return "error";
  return "warning";
}

export function checkLabel(pr: FlowPr): string {
  if (pr.checks === "passed") return "checks passed";
  if (pr.checks === "failed") return "checks failed";
  if (pr.mergeable === "conflicting") return "conflicting";
  if (pr.checks === "none") return "no checks";
  return "checks pending";
}

export function checkNames(pr: FlowPr): string {
  const failing = pr.failingChecks ?? [];
  const pending = pr.pendingChecks ?? [];
  const parts = [...failing, ...pending];
  if (parts.length === 0) {
    if (pr.checks === "none") return "No checks reported.";
    return "No failing or pending checks.";
  }
  return parts.join(", ");
}
