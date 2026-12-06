export type Mode = "goal" | "issues" | "flow" | "codebase" | "devboard";
export type Theme = "dark" | "light";

/**
 * What a notification card's own issue filing has done. `disabled` means the
 * dashboard has no reporting address; `failed` carries the server's reason and
 * offers a retry.
 */
export type NotificationIssueState =
  | { status: "pending" }
  | { status: "filed"; href: string }
  | { status: "failed"; detail: string }
  | { status: "disabled" };

export interface AdrRecord {
  file: string;
  title: string;
  status: string;
  pending: boolean;
  summary: string;
}

export interface VersionState {
  running: string | null;
  /**
   * What a restart would load now. On a source checkout this is the source
   * version the status bar labels `source`; on an installed host it is the
   * package version under the prefix.
   */
  installed: string | null;
  latest: string | null;
  stale: boolean;
  /** True when the dashboard serves a harness source checkout. */
  source?: boolean;
  /** A replacement that could not start; the fallback control retries it. */
  replacement?: {
    running: string | null;
    installed: string | null;
    error: string;
  } | null;
}

export type IssuesLifecycle = "stopped" | "idle" | "running" | "pausing" | "paused" | "failed";
export type IssuesRunStatus = "running" | "succeeded" | "failed" | "stopped";

export interface IssuesIssue {
  number: number;
  title: string;
  url: string;
  createdAt: string;
  labels: string[];
}

export interface QueuedIssue extends IssuesIssue {
  handled: boolean;
  /** The run that last handled this issue, or null. */
  runId: string | null;
  /** The run of the agent currently working this issue, or null. */
  agentRunId: string | null;
}

export interface IssuesPollState {
  intervalMs: number;
  lastPollAt: string | null;
  nextPollAt: string | null;
  etag: string | null;
  notModified: boolean;
  rateLimitedUntil: string | null;
  error: string | null;
}

export interface IssuesWorkerRecord {
  pid: number;
  startedAt: string;
  stateDir: string;
  harnessVersion: string | null;
  argv: string[];
}

export interface IssuesRunSummary {
  runId: string;
  status: IssuesRunStatus;
  startedAt: string;
  finishedAt: string | null;
  exitCode: number | null;
  issueNumbers: number[];
  activity: number;
  firstStderrLine: string | null;
  /** The harness version that owned the run; absent from an older server. */
  harnessVersion?: string | null;
}

export interface IssuesRunDetail extends IssuesRunSummary {
  repo: string;
  argv: string[];
  cwd: string;
  issues: IssuesIssue[];
  workerPid: number;
  harnessVersion: string | null;
  activityLines: string[];
}

/** The worker's published snapshot, as the dashboard is allowed to see it. */
export interface IssuesSnapshot {
  present: boolean;
  repo: string | null;
  root: string;
  lifecycle: IssuesLifecycle;
  enabled: boolean;
  paused: boolean;
  attached: boolean;
  worker: IssuesWorkerRecord | null;
  poll: IssuesPollState | null;
  queue: QueuedIssue[];
  runs: IssuesRunSummary[];
  agents: IssuesAgent[];
  cooldowns: Record<string, string>;
  lastError: string | null;
  lastExitCode: number | null;
  finishedAt: string | null;
  notice: string | null;
  /**
   * True while this dashboard's accepted Start still runs its stop proof,
   * preflight, or spawn. Optional so a client paired with an older server
   * still validates its snapshot.
   */
  starting?: boolean;
  /** Why the last accepted Start spawned nothing, or null. */
  startError?: string | null;
  /**
   * The start the worker has to defer right now, or null. The worker
   * recomputes it every pass, so it never describes a peer that has ended;
   * optional so a client paired with an older server still validates.
   */
  deferral?: string | null;
  updatedAt: string | null;
  /** Every live issues worker, whatever version started it. */
  workers?: Array<{
    pid: number;
    version: string | null;
    stateDir: string;
    lifecycle: IssuesLifecycle;
  }>;
  /**
   * The dashboard's own tracker reads. Optional so a client paired with an
   * older server still validates its snapshot.
   */
  sync?: IssuesSyncState;
}

/** One dashboard-owned tracker read cycle, independent of the worker. */
export interface IssuesSyncState {
  intervalMs: number;
  lastSyncAt: string | null;
  error: string | null;
}

export interface IssuesActivityEntry {
  text: string;
  append: boolean;
}

export interface RunQuestionOption {
  label: string;
  description?: string;
  recommended: boolean;
}

export interface RunQuestion {
  id: number | string;
  message: string;
  options: RunQuestionOption[];
}

/** One running issue's own concurrent peer. */
export interface IssuesAgent {
  runId: string;
  issueNumber: number;
  /**
   * The issue's title when the run started. The open-issues queue drops a row
   * when its issue closes, so a run finishing after that close still names its
   * issue from this record. Absent on a snapshot from an older server.
   */
  title?: string;
  startedAt: string;
  question: RunQuestion | null;
  acp: { pid: number; argv: string[]; cwd: string } | null;
  /** The harness version of the worker that owns this run. */
  harnessVersion?: string | null;
}

export interface GoalDraftSummary {
  path: string;
  name: string;
  heading: string;
}

export interface GoalDraftDetail extends GoalDraftSummary {
  text: string;
}

export type GoalDraftStatus = "idle" | "running" | "succeeded" | "failed" | "stopped";

export interface GoalDraftRun {
  status: GoalDraftStatus;
  path: string | null;
  startedAt: string | null;
  finishedAt: string | null;
  error: string | null;
  activity: string[];
  question: RunQuestion | null;
}

export type {
  AgentActivityDetail,
  AgentAvailability,
  AgentCadence,
  AgentCycle,
  AgentCycleWindow,
  AgentCyclesDetail,
  AgentDeployRow,
  AgentDescriptor,
  AgentDetail,
  AgentDocumentationEntry,
  AgentIssueRow,
  AgentIssueState,
  AgentLifecycle,
  AgentLimits,
  AgentReleaseRow,
  AgentScope,
  AgentSnapshot,
  AgentSnapshotInput,
  AgentSync,
  AgentSyncState,
  AgentTimerGate,
  AgentWorker,
} from "../../lib/agent-registry.ts";

export type { AgentPromptState } from "../../lib/agent-registry.ts";

export interface SkillSummary {
  name: string;
  description: string;
  /** Which preparation owns the skill; an older server sends neither field. */
  family?: "prepare" | "discover";
  state?: "generated" | "edited" | "missing";
  /** The SKILL.md text; absent from an older server. */
  content?: string;
}

/** The issue reporter's overlay phase, shared between the shell and the overlay. */
export type FeedbackPhase = "idle" | "picking" | "composing" | "sending" | "failed";

/** The UI issue action an armed selection mode files. */
export type FeedbackAction = "REPORT" | "REMOVE" | "REDESIGN";

export interface SkillContradiction {
  skills: [string, string];
  directives: [string, string];
}

export type RunAction = "resolving" | "implementing" | "generating";
export type LifecycleStage = "goal" | "epic" | "adr" | "implementation" | "finished";

export interface LifecycleWork {
  kind: "adr" | "epic";
  id: string;
  url?: string;
}

export interface LifecycleState {
  stage: LifecycleStage;
  pass: number;
  work: LifecycleWork | null;
  paused: boolean;
}

/** The goal run's saved lane-admission setting. */
export interface GoalSettings {
  maxLanes: number;
}

/** The completeness estimate one completed epic-generation pass reported. */
export interface GoalEstimate {
  summary: string;
  percent: number;
  pass: number;
}

export type LaneKind = "generation" | "implementation" | "adr";
export type LaneStatus = "running" | "paused" | "closed" | "failed" | "retrying" | "parked";

export interface LaneEpic {
  number: number;
  title: string;
  url: string;
}

export interface Lane {
  id: string;
  kind: LaneKind;
  epic: LaneEpic | null;
  record: { file: string; title: string } | null;
  attempt: number;
  status: LaneStatus;
  activity: string[];
  question: RunQuestion | null;
}

export type FlowStatus = "none" | "restoring" | "idle" | "running" | "stopped" | "merged";
export type FlowCategory =
  | "contract"
  | "entity"
  | "naming"
  | "data"
  | "dependency"
  | "irreversible"
  | "structure";
export type AnswerTarget = "goal" | "implementation" | "conversation";

export interface FlowFile {
  path: string;
  status: "added" | "modified" | "deleted" | "renamed";
  insertions: number;
  deletions: number;
  diff: string;
  /** Why an untracked file's body was omitted; absent when `diff` holds it. */
  omitted?: "binary" | "large" | "unreadable";
}

export interface FlowDecision {
  id: string;
  category: FlowCategory;
  concept: string;
  summary: string;
  files: string[];
  accepted: boolean;
}

export interface FlowSteeringNote {
  id: string;
  timestamp: string;
  source: string;
  text: string;
  status: "new" | "read";
}

export interface FlowCheckpoint {
  id: string;
  timestamp: string;
  summary: string;
  /** The commit's own changed files, from its parent to the commit itself. */
  files: FlowFile[];
  commit: string;
  verification: "passed" | "failed" | "not-run";
  /** The local check the implementation agent ran for this commit. */
  command?: string;
  output?: string;
  /** The commit page on the forge, once the branch is pushed. */
  commitUrl?: string;
  /** The commit's checks or pipelines page. */
  checksUrl?: string;
  /** The CI run the forge reported for this commit, when it reported one. */
  ciUrl?: string;
}

export interface FlowVerification {
  command: string;
  status: "passed" | "failed" | "not-run";
  timestamp: string;
  output: string;
}

export interface FlowBlocker {
  id: string;
  timestamp: string;
  text: string;
  dismissed: boolean;
}

export interface FlowPr {
  forge: string;
  number: number;
  url: string;
  state: "none" | "draft" | "live" | "merged" | "closed" | "error";
  title?: string;
  /** `mergeable`, `conflicting`, or `unknown`. */
  mergeable?: "mergeable" | "conflicting" | "unknown";
  /** `passed`, `failed`, `pending`, `none`, or `unknown`. */
  checks?: "passed" | "failed" | "pending" | "none" | "unknown";
  failingChecks?: string[];
  pendingChecks?: string[];
}

export interface FlowConversationMessage {
  role: "developer" | "agent";
  text: string;
}

export interface FlowConversation {
  decisionId: string;
  messages: FlowConversationMessage[];
  activity: string[];
  question: RunQuestion | null;
}

export interface FlowGoalCreation {
  activity: string[];
  question: RunQuestion | null;
  /** Why the interview could not resume its OMP session, when it could not. */
  error?: string | null;
}

export interface FlowHistoryEntry {
  sessionId: string;
  goal: string;
  pr: FlowPr | null;
}

export interface FlowSnapshot {
  sessionId: string | null;
  status: FlowStatus;
  surgicalChange: boolean;
  goal: string;
  decisionBoard: string;
  worktree: string | null;
  branch: string | null;
  baseRevision: string | null;
  files: FlowFile[];
  decisions: FlowDecision[];
  steering: FlowSteeringNote[];
  checkpoints: FlowCheckpoint[];
  verification: FlowVerification | null;
  blockers: FlowBlocker[];
  pr: FlowPr | null;
  /** Every recorded request, ordered bottom to top. */
  prs?: FlowPr[];
  /** The loadable skill names the skills drop-down lists. */
  skills?: string[];
  prError: string | null;
  leftover: string | null;
  question: RunQuestion | null;
  goalCreation: FlowGoalCreation | null;
  conversation: FlowConversation | null;
  activity: string[];
  notice: string | null;
  history: FlowHistoryEntry[];
}

export type Confidence = "observed" | "declared" | "inferred" | "unknown";

export interface Leaf {
  value: unknown;
  evidence: string[];
  confidence: Confidence;
  reason?: string;
}

export interface Labelled {
  language: string;
  text: string;
}

export interface Concept {
  id: string;
  prefLabels: Labelled[];
  altLabels?: Labelled[];
  definitions?: Labelled[];
  status: string;
  origin: string;
  kind: string;
  grounding?: unknown[];
}

export interface Glossary {
  boundedContext: string;
  titles: Labelled[];
  concepts: Concept[];
}

/** How often one concept is used across the host's documentation and source. */
export interface ConceptUsage {
  count: number;
  files: number;
  examples: string[];
}

/** Usage keyed by bounded context, then concept id. */
export type GlossaryUsage = Record<string, Record<string, ConceptUsage>>;

/** The crawl's own judgment of how much a concept matters to the project. */
export interface ConceptSignificance {
  score: number;
  reason: string;
}

/** Significance keyed by bounded context, then concept id. */
export type GlossarySignificance = Record<string, Record<string, ConceptSignificance>>;

export interface CodebaseSkill {
  name: string;
  state: "generated" | "edited" | "missing";
  baseline: string | null;
  live: string | null;
}

/**
 * A skill page's state: `pending` while the published manifest lists no entry,
 * because no Codebase agent has generated the file yet; `missing` stays the
 * published entry whose live file is gone.
 */
export type CodebaseSkillState = "pending" | CodebaseSkill["state"];

export interface Freshness {
  project: string;
  commit: string;
  dirty: boolean;
  discoveredAt: string;
}

/** One measured distribution the PR Style page renders. */
export interface PrStyleDistribution {
  count: number;
  mean: number | null;
  p25: number | null;
  p50: number | null;
  p75: number | null;
  p90: number | null;
  max: number | null;
}

export interface PrStyleBand {
  label: string;
  count: number;
  share: number;
}

export interface PrStyleType {
  type: string;
  count: number;
  share: number;
}

/** One merged description the analyzer quoted verbatim. */
export interface PrStyleExemplar {
  number: number;
  title: string;
  body: string;
}

/** The analyzer's structured facts; every number is its own measurement. */
export interface PrStyleFacts {
  project: string;
  forge: string;
  host: string;
  source: string;
  degraded: boolean;
  /** The concrete reason a degraded profile could not read the forge. */
  unavailable: string | null;
  selection: string;
  sample: {
    count: number;
    limit: number;
    primary: number;
    automation: number;
    automationFamilies: Array<{ family: string; count: number }>;
  };
  window: { from: string; to: string } | null;
  size: {
    lines: PrStyleDistribution;
    additions: PrStyleDistribution;
    deletions: PrStyleDistribution;
    files: PrStyleDistribution;
    bands: PrStyleBand[];
    ceilingLines: number | null;
    ceilingFiles: number | null;
    counted: number;
  };
  title: {
    conventional: number;
    of: number;
    dominantType: string | null;
    scopes: Array<{ scope: string; count: number }>;
    medianChars: number | null;
    types: PrStyleType[];
  };
  description: {
    withBody: number;
    empty: number;
    medianLines: number | null;
    medianChars: number | null;
    openers: Array<{ kind: string; count: number }>;
    headings: Array<{ heading: string; count: number }>;
  };
  branch: {
    of: number;
    withWorkItem: number;
    prefixes: Array<{ prefix: string; count: number }>;
  };
  exemplars: PrStyleExemplar[];
}

/** The published PR Style profile and the body its managed skill carries. */
export interface PrStyleProfile {
  schemaVersion: number;
  freshness: Freshness;
  description: string;
  body: string;
  facts: PrStyleFacts;
}

/** The pull requests the requested count selected. */
export interface PrKnowledgeSelection {
  kind: "newest" | "all";
  count: number;
}

/** The published PR comment knowledge document. */
export interface PrKnowledge {
  schemaVersion: number;
  freshness: Freshness;
  project: string;
  requestedCount: number;
  selection: PrKnowledgeSelection;
  processed: number[];
  reviewedRange: { from: number; to: number } | null;
  rules: string[];
  pitfalls: string[];
  open: string[];
}

/** One saved manual target and its last publication, if any. */
export interface RetainedRemoteProject {
  url: string;
  owner: string;
  repo: string;
  /** ISO time the target was last saved or its last discovery completed. */
  completedAt: string;
}

/** The target Codebase reads and writes: this host, or a saved manual target. */
export type CodebaseTarget =
  | { kind: "host" }
  | {
      kind: "remote";
      url: string;
      owner: string;
      repo: string;
      /** True while the active project's transient clone exists for a run. */
      checkout: boolean;
    };

/** One discovery card's prompt, as the server read it. */
export interface CodebaseAgentPrompt {
  agent: string;
  text: string | null;
  error: string | null;
}

/** The artifact one discovery agent publishes, as the Overview reads it. */
export interface CodebaseAgentArtifact {
  name: string | null;
  path: string | null;
  exists: boolean;
}

/** One discovery card's run state and its own prompt file. */
export interface CodebaseAgentState {
  id: string;
  label: string;
  command: string;
  state: "never run" | "idle" | "running" | "answer" | "succeeded" | "failed";
  startedAt: string | null;
  endedAt: string | null;
  error: string | null;
  artifact?: CodebaseAgentArtifact;
  prompt: CodebaseAgentPrompt | null;
}

/** One one-time setup step the served checkout still owes Codebase. */
export interface CodebaseSetupStep {
  id: string;
  label: string;
  satisfied: boolean;
  reasons: string[];
  running: boolean;
  error: string | null;
}

/** The live setup run the Overview reports and stops. */
export interface CodebaseSetupRun {
  step: string;
  runId: string;
  startedAt: string;
  activity: string[];
}

export interface CodebaseStatePayload {
  active: boolean;
  /**
   * The server's clone-to-first-run phase: `discover_active` holds while no
   * run exists yet. Additive: an older server sends no field, so it reads idle.
   */
  starting?: boolean;
  runId: string | null;
  startedAt: string | null;
  /** The agent the active run belongs to, or null when nothing runs. */
  activeAgent: string | null;
  /**
   * The id of the decision the run is waiting on, or null when it waits on
   * none. Additive: the snapshot is authoritative for a question the page
   * already showed, so an absent or null id drops it.
   */
  questionId?: string | number | null;
  /** True while the eight agents run as one Run all sequence. */
  runningAll: boolean;
  /**
   * The step a Run all sequence halted on, or null. Additive: an older server
   * sends neither field, so the Overview entry stays idle after its failure.
   */
  allFailed?: string | null;
  /** The eight discovery cards in sidebar order. */
  agents: CodebaseAgentState[];
  interrupted: boolean;
  stale: boolean;
  warnings: string[];
  busy: string | null;
  error: string | null;
  /** True only when the dashboard serves a harness source checkout. */
  remoteAvailable: boolean;
  /** Saved manual targets, newest completed discovery first. */
  retained: RetainedRemoteProject[];
  /** `owner/name` of the repository being read, or null outside a GitHub remote. */
  repository: string | null;
  target: CodebaseTarget;
  cloning: { url: string } | null;
  /**
   * The live checkout's project while it differs from the selected target. The
   * header names it; the strip keeps the selected target. Additive: an older
   * server sends neither field, so the header falls back to the target.
   */
  running?: { url: string } | null;
  manifest: unknown;
  freshness: Freshness | null;
  sheet: Record<string, unknown> | null;
  /** The manifest's invocations for the commands the sheet recorded. */
  commandAliases?: Array<{ command: string; alias: string }>;
  dependencyRepositories: Record<string, string>;
  /** The VS Code handoff for each Overview path reference that resolves. */
  overviewLinks: Record<string, string>;
  /** Null until the PR Style agent publishes, or when its file is unreadable. */
  prStyle: PrStyleProfile | null;
  /** Null until the PR Comment Knowledge agent publishes, or when its file is unreadable. */
  prKnowledge: PrKnowledge | null;
  glossaries: Glossary[];
  glossaryUsage: GlossaryUsage;
  glossarySignificance: GlossarySignificance;
  decisions: unknown[];
  skills: CodebaseSkill[];
  /** Additive: an older server sends no setup step, so none renders. */
  setup?: CodebaseSetupStep[];
  /** Additive: null unless a setup run is live. */
  setupRun?: CodebaseSetupRun | null;
}

export type CodebaseTabId =
  | "overview"
  | "glossary"
  | "pr-style"
  | "pr-comment-knowledge"
  | "discover-testing-strategy"
  | "discover-naming-conventions"
  | "discover-coding-conventions"
  | "discover-architecture-boundaries"
  | "discover-glossary"
  | "pr-style-profile"
  | "pr-comment-knowledge-skill";

export interface CodebaseTab {
  id: CodebaseTabId;
  label: string;
  skill: string | null;
}

/** One visible turn of the element-scoped Ask conversation. */
export interface AskTurn {
  role: "DEVELOPER" | "AGENT";
  text: string;
}

/** The captured element an Ask question travels with. */
export interface AskContext {
  route: string;
  url: string;
  selector: string;
  viewport: string;
  captured_at: string;
  visible_text: string;
  dom_excerpt: string;
}

/** The two providers the harness can authenticate. */
export type ProviderId = "opencode-go" | "openrouter";
export type ProviderUsageStatus = "ok" | "near-limit" | "exhausted" | "invalid" | "unknown";

export interface ProviderWindow {
  key: string;
  label: string;
  percentUsed: number | null;
  remainingFraction: number;
  resetsAt: string | null;
}

export interface ProviderSubscription {
  id: string;
  provider: ProviderId;
  providerName: string;
  label: string;
  enabled: boolean;
  maskedKey: string;
  status: ProviderUsageStatus;
  windows: ProviderWindow[];
  remainingFraction: number | null;
  lastCheckedAt: string | null;
  error: string | null;
}

export interface ProviderSelection {
  provider: ProviderId;
  providerName: string;
  label: string;
  model: string;
  remainingFraction: number | null;
}

export interface ProvidersState {
  subscriptions: ProviderSubscription[];
  selection: ProviderSelection | null;
  refusal: string | null;
  rule: string;
}
