import { connection, type ConnectionStore } from "./connection.svelte";
import { dependencyName } from "../../lib/dependencies.ts";
import { commandAlias, scalarText, sectionLeaf } from "./codebase-format";
import {
  conceptSignificance,
  conceptUsage,
  glossaryHasSignificance,
} from "./codebase-glossary";
import type {
  ConceptSignificance,
  ConceptUsage,
  CodebaseAgentPrompt,
  CodebaseAgentState,
  CodebaseSkill,
  CodebaseSkillState,
  CodebaseSetupRun,
  CodebaseSetupStep,
  CodebaseStatePayload,
  CodebaseTarget,
  Freshness,
  Glossary,
  GlossarySignificance,
  GlossaryUsage,
  PrKnowledge,
  PrStyleProfile,
  RetainedRemoteProject,
  RunQuestion,
  RunQuestionOption,
} from "./types";

type Message = Record<string, unknown>;

function isObject(value: unknown): value is Record<string, unknown> {
  return typeof value === "object" && value !== null;
}

function appendLine(lines: string[], text: string, append: boolean): string[] {
  if (append && lines.length > 0) {
    return [...lines.slice(0, -1), (lines[lines.length - 1] ?? "") + text];
  }
  return [...lines, text];
}

function sameTarget(left: CodebaseTarget | null, right: CodebaseTarget): boolean {
  if (left === null || left.kind !== right.kind) return false;
  if (left.kind === "remote" && right.kind === "remote") return left.url === right.url;
  return true;
}

export class CodebaseStore {
  /** The socket every command goes through; a test supplies its own. */
  private readonly socket: ConnectionStore;

  constructor(socket: ConnectionStore = connection) {
    this.socket = socket;
  }

  /**
   * Clears the operation flags before a reconnect's state requests are sent.
   * A stop frame missed during the disconnect otherwise leaves the tab busy,
   * while the server's replayed snapshot restores a run that is still active.
   */
  resetActiveOperations(): void {
    this.active = false;
    this.starting = false;
    this.activeAgent = null;
    this.runningAll = false;
    this.allFailed = null;
    this.runId = null;
    this.startedRunId = null;
    this.startedAt = null;
    this.question = null;
    this.answerDraft = "";
    this.interrupted = false;
    this.setupRun = null;
    this.setupActivity = [];
  }

  state = $state<CodebaseStatePayload | null>(null);
  active = $state(false);
  /** The server's clone-to-first-run phase; the server refuses changes then. */
  starting = $state(false);
  /** The agent the active run belongs to. */
  activeAgent = $state<string | null>(null);
  runningAll = $state(false);
  /** The step a Run all sequence halted on, or null while it runs or succeeds. */
  allFailed = $state<string | null>(null);
  runId = $state<string | null>(null);
  /**
   * The run the last `codebaseStarted` frame announced. The workspace poll
   * replays that frame once a second while a run exists, so a frame naming
   * this run is a replay of a transition this page already applied.
   */
  private startedRunId: string | null = null;
  startedAt = $state<string | null>(null);
  /** The active agent's lines, shown by the shared run tag. */
  activity = $state<string[]>([]);
  question = $state<RunQuestion | null>(null);
  /** Every agent's own pending question. */
  agentQuestions = $state<Record<string, RunQuestion | null>>({});
  /** Every card's prompt, from the connect replay and each later read. */
  promptStates = $state<Record<string, CodebaseAgentPrompt>>({});
  error = $state<string | null>(null);
  /**
   * One revision per `codebaseError` frame. A control that dispatches a
   * Codebase command reads it as its refusal answer: every error, the same
   * message repeated included, changes it.
   */
  errorRevision = $state(0);
  /** The agent whose run failed; its own card carries that failure. */
  errorAgent = $state<string | null>(null);
  warnings = $state<string[]>([]);
  interrupted = $state(false);
  answerDraft = $state("");
  /** The URL field of the source-checkout-only remote target strip. */
  remoteUrl = $state("");
  /**
   * The PR Comment Knowledge count field, kept as typed. `0` means all
   * history; blank and non-integer values are refused before a start.
   */
  prKnowledgeCount = $state("100");
  /** The live setup run, or null when no setup runs. */
  setupRun = $state<CodebaseSetupRun | null>(null);
  /** The live setup run's activity lines. */
  setupActivity = $state<string[]>([]);
  /** The first concrete error the last setup run reported. */
  setupError = $state<string | null>(null);

  /** The concrete reason the typed count cannot be sent, or null when it can. */
  get prKnowledgeCountError(): string | null {
    const text = this.prKnowledgeCount.trim();
    if (text.length === 0) {
      return "Enter a pull request count: 0 for all pull requests, or a positive integer.";
    }
    if (!/^[0-9]+$/.test(text)) {
      return `Count must be 0 for all pull requests or a positive integer; got ${text}.`;
    }
    return null;
  }

  /** The count a start sends; null while the typed value is refused. */
  get prKnowledgeCountValue(): number | null {
    if (this.prKnowledgeCountError !== null) return null;
    return Number(this.prKnowledgeCount.trim());
  }

  setPrKnowledgeCount(value: string): void {
    this.prKnowledgeCount = value;
  }

  get remoteAvailable(): boolean {
    return this.state?.remoteAvailable === true;
  }

  get target(): CodebaseTarget {
    return this.state?.target ?? { kind: "host" };
  }

  /** The repository identity the head shows: `owner/name` when it is known. */
  get repository(): string | null {
    if (typeof this.state?.repository === "string" && this.state.repository.length > 0) {
      return this.state.repository;
    }
    const target = this.target;
    return target.kind === "remote" ? `${target.owner}/${target.repo}` : null;
  }

  get remoteTarget(): Extract<CodebaseTarget, { kind: "remote" }> | null {
    const target = this.target;
    return target.kind === "remote" ? target : null;
  }

  /** Every retained remote project, newest completed discovery first. */
  get retained(): RetainedRemoteProject[] {
    return Array.isArray(this.state?.retained) ? this.state.retained : [];
  }

  /** True while the remote target cannot be changed without a refusal. */
  get remoteChangeDisabled(): boolean {
    return this.remoteChangeTitle !== undefined;
  }

  /**
   * The one start refusal: every reason a start or a remote change is refused,
   * in the order the strip reads them. A control with agent-specific wording
   * passes it as `runningTitle`; `starting` names no agent and keeps the
   * shared phrase. The remote start reads it first and then requires its URL.
   */
  startRefusal(runningTitle = "A Codebase run is active"): string | undefined {
    if (!this.socket.open) return "Not connected";
    if (this.cloning !== null) return "A repository clone is running";
    if (this.runningAll) return "Run all is running";
    if (this.active) return runningTitle;
    if (this.starting) return "A Codebase run is active";
    return this.busy ?? undefined;
  }

  get remoteChangeTitle(): string | undefined {
    return this.startRefusal();
  }

  get cloning(): { url: string } | null {
    return this.state?.cloning ?? null;
  }

  /** The live checkout's project while it differs from the selected target. */
  get running(): { url: string } | null {
    return this.state?.running ?? null;
  }

  /**
   * The URL of the project the page shows: an in-flight clone wins, then the
   * live checkout, then the selected target. The remote strip never reads it;
   * that strip shows the selected target alone.
   */
  get shownUrl(): string | null {
    return this.running?.url ?? this.cloning?.url ?? this.remoteTarget?.url ?? null;
  }

  /** The remote start control's disabled state; its title names the reason. */
  get remoteStartDisabled(): boolean {
    return this.remoteStartTitle !== undefined;
  }

  get remoteStartTitle(): string | undefined {
    const refusal = this.startRefusal();
    if (refusal !== undefined) return refusal;
    const url = this.remoteUrl.trim();
    if (url.length === 0) return "Enter a GitHub repository URL";
    if (url === this.remoteTarget?.url) return "This repository is already the active scope";
    return undefined;
  }

  /** The eight discovery cards, in sidebar order. */
  get agents(): CodebaseAgentState[] {
    return Array.isArray(this.state?.agents) ? this.state.agents : [];
  }

  agent(id: string): CodebaseAgentState | null {
    return this.agents.find((entry) => entry?.id === id) ?? null;
  }

  agentPrompt(id: string): CodebaseAgentPrompt | null {
    return this.promptStates[id] ?? this.agent(id)?.prompt ?? null;
  }

  agentQuestionOf(id: string): RunQuestion | null {
    return this.agentQuestions[id] ?? null;
  }

  /** The first reason this card cannot start, or undefined when it can. */
  agentStartTitle(id: string): string | undefined {
    if (id === "discover-pr-knowledge" && this.prKnowledgeCountError !== null) {
      return this.prKnowledgeCountError;
    }
    const runningTitle =
      this.activeAgent === id
        ? `${this.agent(id)?.label ?? id} is running`
        : `${this.agent(this.activeAgent ?? "")?.label ?? "Another discovery agent"} is running`;
    return this.startRefusal(runningTitle);
  }

  agentStartDisabled(id: string): boolean {
    return this.agentStartTitle(id) !== undefined;
  }

  get busy(): string | null {
    return this.state?.busy ?? null;
  }

  get stale(): boolean {
    return this.state?.stale === true;
  }

  get freshness(): Freshness | null {
    return this.state?.freshness ?? null;
  }

  get sheet(): Record<string, unknown> | null {
    return this.state?.sheet ?? null;
  }

  get repositories(): Record<string, string> {
    const value = this.state?.dependencyRepositories;
    return typeof value === "object" && value !== null ? value : {};
  }

  /** The repository URL an installed package behind this entry declares. */
  repositoryLink(line: string): string | null {
    const name = dependencyName(line);
    if (name.length === 0) return null;
    return this.repositories[name] ?? this.repositories[name.toLowerCase()] ?? null;
  }

  /**
   * The server's VS Code handoff for one Overview path reference, or null when
   * the value stays plain text: a missing path, an absolute or outside-checkout
   * path, or any reference of a retained remote target.
   */
  pathLink(reference: string): string | null {
    const href = this.state?.overviewLinks?.[reference.trim()];
    return typeof href === "string" && href.startsWith("vscode://file/") ? href : null;
  }

  get prStyle(): PrStyleProfile | null {
    return this.state?.prStyle ?? null;
  }

  get prKnowledge(): PrKnowledge | null {
    return this.state?.prKnowledge ?? null;
  }

  get hasArtifacts(): boolean {
    return (
      this.sheet !== null ||
      this.contexts.length > 0 ||
      this.skills.length > 0 ||
      this.prStyle !== null ||
      this.prKnowledge !== null
    );
  }

  get displayError(): string | null {
    return this.error ?? this.state?.error ?? null;
  }

  /**
   * The failure the shared notice stack may show. A run failure names its
   * agent and belongs on that agent's own card, so the stack carries only a
   * failure that names no agent.
   */
  get noticeError(): string | null {
    return this.error !== null && this.errorAgent === null
      ? this.error
      : (this.state?.error ?? null);
  }

  get displayedWarnings(): string[] {
    return this.warnings.length > 0 ? this.warnings : (this.state?.warnings ?? []);
  }

  get contexts(): Glossary[] {
    return Array.isArray(this.state?.glossaries) ? this.state.glossaries : [];
  }

  get glossaryUsage(): GlossaryUsage {
    const value = this.state?.glossaryUsage;
    return typeof value === "object" && value !== null ? value : {};
  }

  get glossarySignificance(): GlossarySignificance {
    const value = this.state?.glossarySignificance;
    return typeof value === "object" && value !== null ? value : {};
  }

  /** True when the published glossary carries at least one crawl score. */
  get glossaryHasScores(): boolean {
    return glossaryHasSignificance(this.contexts, this.glossarySignificance);
  }

  usageFor(context: string, id: string): ConceptUsage {
    return conceptUsage(this.glossaryUsage, context, id);
  }

  significanceFor(context: string, id: string): ConceptSignificance | null {
    return conceptSignificance(this.glossarySignificance, context, id) ?? null;
  }

  /** The invocation that runs the whole suite, preferring the manifest's own alias. */
  get testCommand(): string {
    const leaf = sectionLeaf(this.sheet?.commands, "test");
    if (leaf === undefined || leaf.confidence === "unknown") return "";
    return this.aliasFor(scalarText(leaf.value));
  }

  /** The command to show for a recorded command: its declared alias when one exists. */
  aliasFor(command: string): string {
    return commandAlias(this.state?.commandAliases, command);
  }

  /** The Overview run control's disabled reason; a single run disables it too. */
  get startTitle(): string | undefined {
    return this.startRefusal(
      `${this.agent(this.activeAgent ?? "")?.label ?? "A discovery agent"} is running`,
    );
  }

  get startDisabled(): boolean {
    return this.startTitle !== undefined;
  }

  get skills(): CodebaseSkill[] {
    return Array.isArray(this.state?.skills) ? this.state.skills : [];
  }

  skill(name: string): CodebaseSkill | null {
    return this.skills.find((skill) => skill.name === name) ?? null;
  }

  /**
   * A skill's page state. No published entry is `pending`, because no Codebase
   * agent has generated the file yet; a published entry whose live file is gone
   * stays `missing`, the only state `Live file missing` names.
   */
  skillState(name: string): CodebaseSkillState {
    const entry = this.skill(name);
    if (entry === null) return "pending";
    return entry.live === null ? "missing" : entry.state;
  }

  /** The live skill file's bytes, or its generated baseline while it is missing. */
  skillText(name: string): string {
    const entry = this.skill(name);
    return entry?.live ?? entry?.baseline ?? "";
  }

  /** Runs the six agents in their fixed order from the Overview page. */
  start(): boolean {
    if (this.startRefusal() !== undefined) return false;
    return this.socket.send({ type: "codebaseProject" });
  }

  /** Starts exactly one agent; another live run refuses it at the server too. */
  startAgent(id: string): boolean {
    if (this.startRefusal() !== undefined) return false;
    if (id === "discover-pr-knowledge") {
      const count = this.prKnowledgeCountValue;
      if (count === null) return false;
      return this.socket.send({ type: "codebaseAgent", agent: id, count });
    }
    return this.socket.send({ type: "codebaseAgent", agent: id });
  }

  /**
   * Sends exactly one `saveCodebaseRemote` for the trimmed URL, and reports
   * whether it sent it. The field keeps the URL through the clone, so a refused
   * URL is still there to correct and the saved scope stays visible.
   */
  saveRemote(): boolean {
    const url = this.remoteUrl.trim();
    if (url.length === 0 || this.remoteStartTitle !== undefined) return false;
    this.socket.send({ type: "saveCodebaseRemote", url });
    return true;
  }

  /** Returns to this checkout's own artifacts; saved targets are kept. */
  clearRemote(): void {
    this.remoteUrl = "";
    this.socket.send({ type: "clearCodebaseRemote" });
  }

  /** Switches to a saved target; never clones or crawls. */
  switchRemote(url: string): void {
    if (url.length === 0 || url === this.remoteTarget?.url) return;
    this.remoteUrl = url;
    this.socket.send({ type: "switchCodebaseRemote", url });
  }

  /** Deletes one saved target; the host target returns when it was active. */
  removeRemote(url: string): void {
    if (url.length === 0) return;
    this.socket.send({ type: "removeCodebaseRemote", url });
  }

  stop(): void {
    this.socket.send({ type: "stopCodebase" });
  }

  /** The served checkout's one-time setup steps, in display order. */
  get setup(): CodebaseSetupStep[] {
    const steps = this.state?.setup ?? [];
    const running = this.setupRun?.step ?? null;
    return steps.map((step) => ({
      ...step,
      running: step.running || step.id === running,
    }));
  }

  setupStep(id: string): CodebaseSetupStep | null {
    return this.setup.find((step) => step.id === id) ?? null;
  }

  get setupRunning(): boolean {
    return this.setupRun !== null;
  }

  /** Starts one setup step once; a second live setup run is refused. */
  startSetup(id: string): boolean {
    if (this.setupStep(id)?.satisfied === true) return false;
    if (this.setupRunning || this.startRefusal() !== undefined) return false;
    return this.socket.send({ type: "startCodebaseSetup", step: id });
  }

  stopSetup(): void {
    if (!this.setupRunning) return;
    this.socket.send({ type: "stopCodebaseSetup" });
  }

  setupStartTitle(id: string): string | undefined {
    const step = this.setupStep(id);
    if (step === null) return "This setup step is not available";
    if (step.satisfied) return "This setup step is already satisfied";
    const refusal = this.startRefusal();
    if (refusal !== undefined) return refusal;
    return undefined;
  }

  /**
   * Sends one answer to the run that asked it. Returns false when nothing was
   * sent, so the control keeps the draft and shows no busy word. The panel, the
   * agent's entry, and the typed draft stay until a snapshot stops naming the
   * question, so a refused or undelivered answer costs neither.
   */
  answer(value: string): boolean {
    if (this.question === null) return false;
    const trimmed = value.trim();
    if (trimmed.length === 0) return false;
    const id = this.question.id;
    return this.socket.send({ type: "answerCodebase", id, value: trimmed });
  }

  /**
   * Keeps the pending question and its per-agent entries only while the
   * snapshot names that id. An answer sent from another page clears the id
   * server-side, so the next poll drops a panel this page can no longer
   * answer; a replayed id keeps the panel and the typed `answerDraft`.
   */
  private reconcileQuestion(pending: string | number | null | undefined): void {
    const named =
      typeof pending === "string" || typeof pending === "number" ? String(pending) : null;
    if (named === null) {
      this.question = null;
      this.agentQuestions = {};
      this.answerDraft = "";
      return;
    }
    if (this.question === null || String(this.question.id) !== named) {
      this.question = null;
      this.answerDraft = "";
    }
    for (const [agent, question] of Object.entries(this.agentQuestions)) {
      if (question !== null && String(question.id) !== named) this.agentQuestions[agent] = null;
    }
  }

  private applySnapshot(payload: CodebaseStatePayload): void {
    const previousTarget = this.state?.target ?? null;
    this.state = payload;
    // Entering or leaving a saved target forgets the previous scope's run
    // failure; a refusal to change scope names the same target and keeps it.
    // The first snapshot has no previous scope, so a failure the workspace
    // read delivered ahead of it survives instead of being forgotten.
    if (previousTarget !== null && !sameTarget(previousTarget, payload.target)) {
      this.error = null;
      this.errorAgent = null;
    }
    this.active = payload.active === true;
    this.starting = payload.starting === true;
    this.activeAgent =
      typeof payload.activeAgent === "string" ? payload.activeAgent : null;
    this.runningAll = payload.runningAll === true;
    this.allFailed = typeof payload.allFailed === "string" ? payload.allFailed : null;
    this.reconcileQuestion(this.active ? payload.questionId : null);
    if (Array.isArray(payload.agents)) {
      const prompts = { ...this.promptStates };
      for (const entry of payload.agents) {
        if (entry?.prompt !== null && entry?.prompt !== undefined) {
          prompts[entry.id] = entry.prompt;
        }
      }
      this.promptStates = prompts;
    }
    this.runId = typeof payload.runId === "string" ? payload.runId : null;
    this.startedAt = typeof payload.startedAt === "string" ? payload.startedAt : null;
    this.warnings = Array.isArray(payload.warnings)
      ? payload.warnings.filter((warning): warning is string => typeof warning === "string")
      : [];
    this.interrupted = payload.interrupted === true;
    // The active target is the remembered scope: the field shows its URL, so a
    // reload never looks like the setup was forgotten. A draft the operator is
    // typing for another repository stays until they save, switch, or clear.
    const activeUrl = payload.target?.kind === "remote" ? payload.target.url : null;
    const previousUrl = previousTarget?.kind === "remote" ? previousTarget.url : null;
    const typed = this.remoteUrl.trim();
    if (activeUrl !== null) {
      if (typed.length === 0 || typed === previousUrl) this.remoteUrl = activeUrl;
    } else if (previousUrl !== null && typed === previousUrl) {
      this.remoteUrl = "";
    }
    this.setupRun = payload.setupRun ?? null;
    this.setupActivity = this.setupRun?.activity ?? [];
  }

  handleEvent(message: Message): void {
    const type = message.type;

    if (type === "codebaseState" && isObject(message.state)) {
      this.applySnapshot(message.state as unknown as CodebaseStatePayload);
      return;
    }
    if (type === "codebaseStarted") {
      const agent = typeof message.agent === "string" ? message.agent : null;
      const runId = typeof message.runId === "string" ? message.runId : null;
      const replayed = runId !== null && runId === this.startedRunId;
      this.startedRunId = runId;
      this.active = true;
      this.activeAgent = agent;
      if (runId !== null) this.runId = runId;
      this.startedAt = typeof message.startedAt === "string" ? message.startedAt : null;
      // The replay resends the run's complete activity log, so the log is
      // rebuilt from it either way; only a transition clears the answer.
      this.activity = [];
      if (replayed) return;
      if (agent !== null) {
        this.agentQuestions[agent] = null;
      }
      this.question = null;
      this.answerDraft = "";
      this.error = null;
      this.errorAgent = null;
      return;
    }
    if (type === "codebaseActivity" && typeof message.text === "string") {
      const agent = typeof message.agent === "string" ? message.agent : null;
      if (agent === null || agent === this.activeAgent) {
        this.activity = appendLine(this.activity, message.text, message.append === true);
      }
      return;
    }
    if (
      type === "codebaseQuestion" &&
      (typeof message.id === "string" || typeof message.id === "number") &&
      typeof message.message === "string" &&
      Array.isArray(message.options)
    ) {
      const question: RunQuestion = {
        id: message.id,
        message: message.message,
        options: message.options as RunQuestionOption[],
      };
      const agent = typeof message.agent === "string" ? message.agent : null;
      if (agent !== null) this.agentQuestions[agent] = question;
      if (agent === null || agent === this.activeAgent) {
        // A replayed frame repeats the question this page already shows; only
        // a different decision discards the answer typed for it.
        const changed = this.question === null || this.question.id !== question.id;
        this.question = question;
        if (changed) this.answerDraft = "";
      }
      return;
    }
    if (type === "codebaseStopped") {
      this.active = false;
      this.activeAgent = null;
      this.startedRunId = null;
      this.question = null;
      this.agentQuestions = {};
      this.answerDraft = "";
      return;
    }
    if (type === "codebaseSetupStarted" && typeof message.step === "string") {
      const runId = typeof message.runId === "string" ? message.runId : "";
      const startedAt = typeof message.startedAt === "string" ? message.startedAt : "";
      this.setupRun = { step: message.step, runId, startedAt, activity: [] };
      this.setupActivity = [];
      this.setupError = null;
      return;
    }
    if (type === "codebaseSetupActivity" && typeof message.text === "string") {
      if (this.setupRun === null || this.setupRun.step !== message.step) return;
      this.setupActivity = appendLine(this.setupActivity, message.text, message.append === true);
      return;
    }
    if (type === "codebaseSetupStopped" && typeof message.step === "string") {
      this.setupRun = null;
      this.setupActivity = [];
      return;
    }
    if (type === "codebaseSetupError" && typeof message.message === "string") {
      this.setupError = message.message;
      this.error = message.message;
      this.errorRevision += 1;
      this.setupRun = null;
      return;
    }
    if (type === "codebasePromptState" && typeof message.agent === "string") {
      const prompt = message.prompt as CodebaseAgentPrompt | null;
      if (prompt !== null && typeof prompt === "object") {
        this.promptStates[message.agent] = prompt;
      }
      return;
    }
    if (type === "codebaseError" && typeof message.message === "string") {
      this.error = message.message;
      this.errorAgent = typeof message.agent === "string" ? message.agent : null;
      this.errorRevision += 1;
    }
  }
}

export const codebase = new CodebaseStore();

