/**
 * The retired command names and the HTTP operation each one became.
 *
 * The client transport reads this table instead of constructing a command
 * frame; the server serves exactly these paths.
 */
export interface RestOperation {
  method: "GET" | "POST" | "PUT" | "PATCH" | "DELETE";
  path: string;
  pathParams: Array<[wire: string, field: string]>;
}

export const REST_OPERATIONS: Record<string, RestOperation> = {
  "listRecords": { method: "GET", path: "/records", pathParams: [] },
  "getGoal": { method: "GET", path: "/goal", pathParams: [] },
  "getFlow": { method: "GET", path: "/flows", pathParams: [] },
  "getProject": { method: "GET", path: "/project", pathParams: [] },
  "getVersion": { method: "GET", path: "/version", pathParams: [] },
  "getMcpTools": { method: "GET", path: "/mcp-tools", pathParams: [] },
  "getOmpCommands": { method: "GET", path: "/omp-commands", pathParams: [] },
  "getInstalledSkills": { method: "GET", path: "/installed-skills", pathParams: [] },
  "getComplexity": { method: "GET", path: "/complexity", pathParams: [] },
  "getResources": { method: "GET", path: "/resources", pathParams: [] },
  "setResources": { method: "PUT", path: "/resources", pathParams: [] },
  "setInstalledSkillEnabled": { method: "PATCH", path: "/installed-skills/{name}", pathParams: [["name", "name"]] },
  "setDeliveryMode": { method: "PUT", path: "/delivery-mode", pathParams: [] },
  "getIssues": { method: "GET", path: "/issues", pathParams: [] },
  "getIssuesRun": { method: "GET", path: "/issues/runs/{run_id}", pathParams: [["run_id", "runId"]] },
  "startIssues": { method: "POST", path: "/issues/workers", pathParams: [] },
  "pauseIssues": { method: "PATCH", path: "/issues/workers", pathParams: [] },
  "resumeIssues": { method: "PUT", path: "/issues/workers", pathParams: [] },
  "stopIssues": { method: "DELETE", path: "/issues/workers", pathParams: [] },
  "checkIssues": { method: "POST", path: "/issues/checks", pathParams: [] },
  "answerIssues": { method: "POST", path: "/issues/runs/{run_id}/answers", pathParams: [["run_id", "runId"]] },
  "closeIssue": { method: "DELETE", path: "/issues/{number}", pathParams: [["number", "number"]] },
  "getGoalDrafts": { method: "GET", path: "/goal-drafts", pathParams: [] },
  "getGoalDraft": { method: "GET", path: "/goal-drafts/{path}", pathParams: [["path", "path"]] },
  "startGoalDraft": { method: "POST", path: "/goal-drafts/{path}/runs", pathParams: [["path", "path"]] },
  "stopGoalDraft": { method: "DELETE", path: "/goal-drafts/{path}/runs", pathParams: [["path", "path"]] },
  "deleteGoalDraft": { method: "DELETE", path: "/goal-drafts/{path}", pathParams: [["path", "path"]] },
  "answerGoalDraft": { method: "POST", path: "/goal-drafts/{path}/answers", pathParams: [["path", "path"]] },
  "getAgents": { method: "GET", path: "/agents", pathParams: [] },
  "getAgent": { method: "GET", path: "/agents/{id}", pathParams: [["id", "id"]] },
  "refreshAgent": { method: "POST", path: "/agents/{id}/refreshes", pathParams: [["id", "id"]] },
  "startAgent": { method: "POST", path: "/agents/{id}/runs", pathParams: [["id", "id"]] },
  "stopAgent": { method: "DELETE", path: "/agents/{id}/runs", pathParams: [["id", "id"]] },
  "setAgentSettings": { method: "PUT", path: "/agents/{id}/settings", pathParams: [["id", "id"]] },
  "disableAgentTimer": { method: "DELETE", path: "/agents/{id}/timer", pathParams: [["id", "id"]] },
  "getAgentPrompt": { method: "GET", path: "/agents/{id}/prompt", pathParams: [["id", "id"]] },
  "restartServer": { method: "POST", path: "/server-restarts", pathParams: [] },
  "startRun": { method: "POST", path: "/runs", pathParams: [] },
  "startLifecycle": { method: "POST", path: "/lifecycles", pathParams: [] },
  "stopLifecycle": { method: "DELETE", path: "/lifecycles", pathParams: [] },
  "pauseLifecycle": { method: "POST", path: "/lifecycle-pauses", pathParams: [] },
  "resumeLifecycle": { method: "DELETE", path: "/lifecycle-pauses", pathParams: [] },
  "setGoalMaxLanes": { method: "PUT", path: "/goal-lane-limit", pathParams: [] },
  "reviseGoal": { method: "POST", path: "/goal-revisions", pathParams: [] },
  "createGoal": { method: "POST", path: "/goal-creations", pathParams: [] },
  "prepareSkills": { method: "POST", path: "/skill-preparations", pathParams: [] },
  "getSkills": { method: "GET", path: "/skills", pathParams: [] },
  "deleteSkill": { method: "DELETE", path: "/skills/{name}", pathParams: [["name", "name"]] },
  "resetImplementation": { method: "POST", path: "/implementation-resets", pathParams: [] },
  "createFlowGoal": { method: "POST", path: "/flows/goals", pathParams: [] },
  "cancelFlowGoal": { method: "DELETE", path: "/flows/goals", pathParams: [] },
  "startFlowImplementation": { method: "POST", path: "/flows/implementations", pathParams: [] },
  "stopFlowImplementation": { method: "DELETE", path: "/flows/implementations", pathParams: [] },
  "setFlowSurgicalChange": { method: "PUT", path: "/flows/surgical-change", pathParams: [] },
  "retryFlowPr": { method: "POST", path: "/flows/pull-request-retries", pathParams: [] },
  "markFlowPrReady": { method: "PATCH", path: "/flows/pull-requests", pathParams: [] },
  "mergeFlowPr": { method: "POST", path: "/flows/pull-request-merges", pathParams: [] },
  "sendFlowSteering": { method: "POST", path: "/flows/steering", pathParams: [] },
  "acceptFlowDecision": { method: "PATCH", path: "/flows/decisions/{id}", pathParams: [["id", "id"]] },
  "refuseFlowDecision": { method: "POST", path: "/flows/decision-refusals", pathParams: [] },
  "openFlowDecision": { method: "POST", path: "/flows/decision-opens", pathParams: [] },
  "closeFlowDecision": { method: "DELETE", path: "/flows/decision-opens", pathParams: [] },
  "sendFlowConversation": { method: "POST", path: "/flows/conversations/messages", pathParams: [] },
  "sendFlowConclusion": { method: "POST", path: "/flows/conclusions", pathParams: [] },
  "dismissFlowBlocker": { method: "DELETE", path: "/flows/blockers/{id}", pathParams: [["id", "id"]] },
  "flowAnswer": { method: "POST", path: "/flows/answers", pathParams: [] },
  "answer": { method: "POST", path: "/answers", pathParams: [] },
  "codebaseProject": { method: "POST", path: "/codebases/scans", pathParams: [] },
  "codebaseAgent": { method: "POST", path: "/codebases/agent-scans", pathParams: [] },
  "startCodebaseSetup": { method: "POST", path: "/codebases/setup-scans", pathParams: [] },
  "stopCodebaseSetup": { method: "DELETE", path: "/codebases/setup-scans", pathParams: [] },
  "saveCodebaseRemote": { method: "POST", path: "/codebases/remotes", pathParams: [] },
  "switchCodebaseRemote": { method: "PATCH", path: "/codebases/remotes", pathParams: [] },
  "removeCodebaseRemote": { method: "DELETE", path: "/codebases/remotes/{url}", pathParams: [["url", "url"]] },
  "clearCodebaseRemote": { method: "DELETE", path: "/codebases/remote-selections", pathParams: [] },
  "stopCodebase": { method: "DELETE", path: "/codebases/scans", pathParams: [] },
  "answerCodebase": { method: "POST", path: "/codebases/answers", pathParams: [] },
  "getCodebase": { method: "GET", path: "/codebases/workspace", pathParams: [] },
  "confirmGlossaryTerm": { method: "PUT", path: "/codebases/glossary-terms/{id}", pathParams: [["id", "id"]] },
  "rejectGlossaryTerm": { method: "DELETE", path: "/codebases/glossary-terms/{id}", pathParams: [["id", "id"]] },
  "ask": { method: "POST", path: "/inquiries/conversations", pathParams: [] },
  "getInquiry": { method: "GET", path: "/inquiries/conversations/{conversation_id}", pathParams: [["conversation_id", "conversationId"]] },
  "closeAsk": { method: "DELETE", path: "/inquiries/conversations/{conversation_id}", pathParams: [["conversation_id", "conversationId"]] },
  "getProviders": { method: "GET", path: "/providers", pathParams: [] },
  "createProvider": { method: "POST", path: "/providers", pathParams: [] },
  "saveProvider": { method: "PUT", path: "/providers/{id}", pathParams: [["id", "id"]] },
  "deleteProvider": { method: "DELETE", path: "/providers/{id}", pathParams: [["id", "id"]] },
  "setProviderEnabled": { method: "PATCH", path: "/providers/{id}", pathParams: [["id", "id"]] },
  "refreshProviders": { method: "POST", path: "/provider-refreshes", pathParams: [] },
};

/** One operation's path with its path parameters from the command object. */
export function resourcePath(
  command: Record<string, unknown>,
  operation: RestOperation,
): string {
  let path = operation.path;
  for (const [wire, field] of operation.pathParams) {
    const value = command[field];
    path = path.replace(`{${wire}}`, encodeURIComponent(String(value ?? "")));
  }
  return path;
}

/** The JSON body a mutation sends: the command fields that are not in the path. */
export function requestBody(
  command: Record<string, unknown>,
  operation: RestOperation,
): Record<string, unknown> {
  const pathFields = new Set(operation.pathParams.map(([, field]) => field));
  const body: Record<string, unknown> = {};
  for (const [key, value] of Object.entries(command)) {
    if (key === "type" || pathFields.has(key)) continue;
    body[key] = value;
  }
  return body;
}

/** The first path field a command leaves out, or `null` when it carries all. */
export function missingPathField(
  command: Record<string, unknown>,
  operation: RestOperation,
): string | null {
  for (const [, field] of operation.pathParams) {
    const value = command[field];
    if (typeof value === "number") continue;
    if (typeof value !== "string" || value.length === 0) return field;
  }
  return null;
}
