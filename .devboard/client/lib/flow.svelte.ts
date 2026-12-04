import { connection } from "./connection.svelte";
import { notifications } from "./notifications.svelte";
import type {
  AnswerTarget,
  FlowBlocker,
  FlowCheckpoint,
  FlowConversation,
  FlowFile,
  FlowGoalCreation,
  FlowHistoryEntry,
  FlowPr,
  FlowSnapshot,
  FlowStatus,
  FlowSteeringNote,
  FlowVerification,
  FlowDecision,
  RunQuestion,
} from "./types";

type Message = Record<string, unknown>;

function isObject(value: unknown): value is Record<string, unknown> {
  return typeof value === "object" && value !== null;
}

const DRAFT_KEY = "devboard.flow.draft";

/** One answer draft a reload carries back to its own question. */
interface StoredDraft {
  sessionId: string;
  target: AnswerTarget;
  questionId: string;
  text: string;
}

function readStoredDraft(): StoredDraft | null {
  try {
    const raw = globalThis.localStorage?.getItem(DRAFT_KEY);
    if (!raw) return null;
    const value = JSON.parse(raw) as Partial<StoredDraft>;
    if (
      typeof value.sessionId !== "string" ||
      (value.target !== "goal" && value.target !== "implementation" && value.target !== "conversation") ||
      typeof value.questionId !== "string" ||
      typeof value.text !== "string"
    ) {
      return null;
    }
    return value as StoredDraft;
  } catch {
    return null;
  }
}

function writeStoredDraft(draft: StoredDraft | null): void {
  try {
    if (draft === null) globalThis.localStorage?.removeItem(DRAFT_KEY);
    else globalThis.localStorage?.setItem(DRAFT_KEY, JSON.stringify(draft));
  } catch {
    // Storage may be unavailable or full; the page draft still works.
  }
}

function appendLine(lines: string[], text: string, append: boolean): string[] {
  if (append && lines.length > 0) {
    return [...lines.slice(0, -1), (lines[lines.length - 1] ?? "") + text];
  }
  return [...lines, text];
}

/**
 * The retained stream lines of one Flow session, kept in this tab so a reload
 * can replay a finished run: the server snapshot carries the live activity
 * only, and its stopped answer is deliberately empty.
 */
const ACTIVITY_KEY_PREFIX = "devboard.flow.activity.";

function activityStorage(): Storage | null {
  try {
    return typeof sessionStorage === "undefined" ? null : sessionStorage;
  } catch {
    return null;
  }
}

function readStoredActivity(sessionId: string | null): string[] {
  if (sessionId === null) return [];
  try {
    const raw = activityStorage()?.getItem(`${ACTIVITY_KEY_PREFIX}${sessionId}`);
    if (raw === null || raw === undefined) return [];
    const parsed: unknown = JSON.parse(raw);
    if (!Array.isArray(parsed)) return [];
    return parsed.filter((line): line is string => typeof line === "string");
  } catch {
    return [];
  }
}

function writeStoredActivity(sessionId: string | null, lines: string[]): void {
  if (sessionId === null) return;
  try {
    const storage = activityStorage();
    if (storage === null) return;
    const key = `${ACTIVITY_KEY_PREFIX}${sessionId}`;
    if (lines.length === 0) storage.removeItem(key);
    else storage.setItem(key, JSON.stringify(lines));
  } catch {
    // A blocked sessionStorage keeps the stream for this page only.
  }
}

export class FlowStore {
  sessionId = $state<string | null>(null);
  status = $state<FlowStatus>("none");
  /** The current session's `surgical change` choice. */
  surgicalChange = $state(false);
  goal = $state("");
  decisionBoard = $state("");
  worktree = $state<string | null>(null);
  branch = $state<string | null>(null);
  baseRevision = $state<string | null>(null);
  files = $state<FlowFile[]>([]);
  decisions = $state<FlowDecision[]>([]);
  steering = $state<FlowSteeringNote[]>([]);
  checkpoints = $state<FlowCheckpoint[]>([]);
  verification = $state<FlowVerification | null>(null);
  blockers = $state<FlowBlocker[]>([]);
  pr = $state<FlowPr | null>(null);
  /** Every recorded request of the session, ordered bottom to top. */
  prs = $state<FlowPr[]>([]);
  /** The loadable skill names the Overview's drop-down lists. */
  skills = $state<string[]>([]);
  /** The request the Pull request page shows; the top row when unset. */
  selectedPr = $state<number | null>(null);
  prError = $state<string | null>(null);
  leftover = $state<string | null>(null);
  question = $state<RunQuestion | null>(null);
  goalCreation = $state<FlowGoalCreation | null>(null);
  conversation = $state<FlowConversation | null>(null);
  activity = $state<string[]>([]);
  /** When this dashboard saw each operation start; the server sends no stamp. */
  implementationStartedAt = $state<string | null>(null);
  goalCreationStartedAt = $state<string | null>(null);
  conversationStartedAt = $state<string | null>(null);
  notice = $state<string | null>(null);
  history = $state<FlowHistoryEntry[]>([]);
  errorMessage = $state<string | null>(null);
  noticeMessage = $state<string | null>(null);

  steeringDraft = $state("");
  /** The words an operator hands the goal interview before it starts. The
   *  draft survives until the server confirms the interview began, so a
   *  refused send never discards them. */
  goalBrief = $state("");
  conversationDraft = $state("");
  conclusionDraft = $state("");
  answers = $state<Record<AnswerTarget, string>>({
    goal: "",
    implementation: "",
    conversation: "",
  });

  refusingId = $state<string | null>(null);
  refuseReason = $state("");

  /** The note this dashboard sent and the server has not confirmed yet. The
   *  draft survives until a `flowSteering` frame or a reconnect snapshot
   *  carries that exact text, so a refused send never discards the operator's
   *  words. */
  pendingSteering: string | null = null;

  /** The answer this dashboard sent and the server has not confirmed yet. The
   *  draft and its question survive until a frame shows the server no longer
   *  holds that question, so a closed transport or a `flowError` refusal never
   *  discards the operator's words. */
  pendingAnswer: { target: AnswerTarget; id: string } | null = null;

  /** The conclusion this dashboard sent and the server has not confirmed yet,
   *  with the board text it was dispatched against. The draft survives until a
   *  `flowDecisionBoard` frame appends that text to that board, so a refused send
   *  never discards the operator's words and a confirmation never leaves them
   *  to be appended a second time. */
  pendingConclusion: { text: string; board: string } | null = null;

  /** The conversation message this dashboard sent and the server has not
   *  confirmed yet. The draft survives until the conversation ends with that
   *  developer message, so a refused send never discards the operator's words
   *  and a confirmation never clears words typed since the dispatch. */
  pendingConversation: { text: string } | null = null;

  /** A stored session this dashboard is still restoring: its state is not
   *  settled yet, so no control that edits it is offered. */
  get restoring(): boolean {
    return this.status === "restoring";
  }

  /** A changed diff with no decision list yet: the change is being classified,
   *  so the board shows a notice and never a file-named row. */
  get classifying(): boolean {
    return this.files.length > 0 && this.decisions.length === 0;
  }

  /** The change could not be classified: its one structure decision carries
   *  every changed file as unclassified. */
  get classificationFailed(): boolean {
    return this.decisions.some(
      (decision) => decision.category === "structure" && decision.concept === "Unclassified changes",
    );
  }

  get startDisabled(): boolean {
    return (
      this.restoring ||
      this.status === "merged" ||
      this.status === "running" ||
      this.goal.trim().length === 0
    );
  }

  get stopDisabled(): boolean {
    return this.status !== "running";
  }

  get surgicalChangeDisabled(): boolean {
    return this.restoring || this.status === "running";
  }

  /** Every request this session holds, falling back to the older single field. */
  get pullRequests(): FlowPr[] {
    if (this.prs.length > 0) return this.prs;
    return this.pr === null ? [] : [this.pr];
  }

  /** The one page the Overview renders: goal, run, or merge readiness. */
  get stage(): 1 | 2 | 3 {
    if (this.pullRequests.length > 0) return 3;
    return this.goal.trim().length > 0 ? 2 : 1;
  }

  get activePr(): FlowPr | null {
    const list = this.pullRequests;
    return list.find((pr) => pr.number === this.selectedPr) ?? list[list.length - 1] ?? null;
  }

  readyDisabledFor(pr: FlowPr): boolean {
    return !(this.status === "stopped" && pr.state === "draft");
  }

  mergeDisabledFor(pr: FlowPr): boolean {
    return !(this.status === "stopped" && pr.state === "live");
  }

  get readyDisabled(): boolean {
    return this.activePr === null || this.readyDisabledFor(this.activePr);
  }

  get mergeDisabled(): boolean {
    return this.activePr === null || this.mergeDisabledFor(this.activePr);
  }

  /** A merged session never ticks again, so a note sent to it is never read. */
  get steeringMerged(): boolean {
    return this.status === "merged";
  }

  get steeringDisabled(): boolean {
    return this.restoring || this.steeringMerged || this.steeringDraft.trim().length === 0;
  }

  get conversationStale(): boolean {
    return (
      this.conversation !== null &&
      !this.decisions.some((decision) => decision.id === this.conversation?.decisionId)
    );
  }

  /**
   * The activity of the lane an answer belongs to. The store appends a
   * `flowActivity` frame to the lane that produced it — an interview's frames
   * land in `goalCreation`, a conversation's in `conversation`, and only a
   * plain implementation's in `activity` — so a `Submit answer` latch reads
   * the lane it answers and never another lane's activity.
   */
  answerActivity(target: AnswerTarget): number {
    if (target === "goal") return this.goalCreation?.activity.length ?? 0;
    if (target === "conversation") return this.conversation?.activity.length ?? 0;
    return this.activity.length;
  }

  decision(id: string): FlowDecision | null {
    return this.decisions.find((decision) => decision.id === id) ?? null;
  }

  file(path: string): FlowFile | null {
    return this.files.find((file) => file.path === path) ?? null;
  }

  checkpoint(id: string): FlowCheckpoint | null {
    return this.checkpoints.find((checkpoint) => checkpoint.id === id) ?? null;
  }

  detailFiles(decision: FlowDecision): FlowFile[] {
    return decision.files
      .map((path) => this.file(path))
      .filter((file): file is FlowFile => file !== null);
  }

  applySnapshot(message: FlowSnapshot): void {
    const previousSession = this.sessionId;
    const previousActivity = this.activity;
    this.sessionId = message.sessionId;
    this.status = message.status;
    this.surgicalChange = message.surgicalChange === true;
    this.goal = message.goal;
    this.decisionBoard = message.decisionBoard;
    this.#settleConclusion(message.decisionBoard);
    this.worktree = message.worktree;
    this.branch = message.branch;
    this.baseRevision = message.baseRevision;
    this.files = message.files;
    this.decisions = message.decisions;
    this.steering = message.steering;
    this.#settleSteering();
    this.checkpoints = message.checkpoints;
    this.verification = message.verification;
    this.blockers = message.blockers;
    this.pr = message.pr;
    this.prs =
      message.prs !== undefined && message.prs.length > 0
        ? message.prs
        : message.pr !== null
          ? [message.pr]
          : [];
    if (
      this.selectedPr !== null &&
      !this.prs.some((pr) => pr.number === this.selectedPr)
    ) {
      this.selectedPr = null;
    }
    this.skills = message.skills ?? [];
    this.prError = message.prError;
    this.leftover = message.leftover;
    this.question = message.question;
    this.goalCreation = message.goalCreation;
    this.conversation = message.conversation;
    this.#settleConversation(message.conversation?.messages ?? []);
    this.activity =
      message.activity.length > 0
        ? message.activity
        : message.sessionId !== null && message.sessionId === previousSession
          ? previousActivity
          : readStoredActivity(message.sessionId);
    if (this.activity.length > 0) writeStoredActivity(this.sessionId, this.activity);
    this.notice = message.notice;
    this.history = message.history;
    this.#restoreDraft();
    this.#settleAnswer();
  }

  /** Keeps the answer field for one question across a reload. The draft names
   *  the session and question it belongs to, so a different question, a
   *  different session, or a finished interview never restores it. */
  setAnswer(target: AnswerTarget, value: string): void {
    this.answers[target] = value;
    const question = this.#pendingQuestion(target);
    if (this.sessionId === null || question === null) {
      if (value.trim().length === 0) writeStoredDraft(null);
      return;
    }
    writeStoredDraft({
      sessionId: this.sessionId,
      target,
      questionId: String(question.id),
      text: value,
    });
  }

  #restoreDraft(): void {
    const stored = readStoredDraft();
    if (stored === null) return;
    const question = this.#pendingQuestion(stored.target);
    const matches =
      this.sessionId !== null &&
      stored.sessionId === this.sessionId &&
      question !== null &&
      String(question.id) === stored.questionId;
    if (matches) {
      this.answers[stored.target] = stored.text;
      return;
    }
    writeStoredDraft(null);
    this.answers[stored.target] = "";
  }

  createGoal(): void {
    if (this.restoring) return;
    const text = this.goalBrief.trim();
    connection.send(
      text.length === 0 ? { type: "createFlowGoal" } : { type: "createFlowGoal", text },
    );
  }

  cancelGoal(): void {
    connection.send({ type: "cancelFlowGoal" });
  }

  retryGoalResume(): void {
    connection.send({ type: "retryFlowGoal" });
  }

  startImplementation(): void {
    connection.send({ type: "startFlowImplementation" });
  }

  stopImplementation(): void {
    connection.send({ type: "stopFlowImplementation" });
  }

  setSurgicalChange(enabled: boolean): void {
    if (this.surgicalChangeDisabled) return;
    connection.send({ type: "setFlowSurgicalChange", enabled });
  }

  toggleDecision(decision: FlowDecision): void {
    connection.send({ type: "acceptFlowDecision", id: decision.id, accepted: !decision.accepted });
  }

  startRefuse(decision: FlowDecision): void {
    this.refusingId = decision.id;
    this.refuseReason = "";
  }

  cancelRefuse(): void {
    this.refusingId = null;
    this.refuseReason = "";
  }

  confirmRefuse(decision: FlowDecision): void {
    connection.send({ type: "refuseFlowDecision", id: decision.id, reason: this.refuseReason });
    this.refusingId = null;
    this.refuseReason = "";
  }

  discuss(decision: FlowDecision): void {
    connection.send({ type: "openFlowDecision", id: decision.id });
  }

  sendSteering(): void {
    if (this.restoring) return;
    const text = this.steeringDraft;
    if (text.trim().length === 0) return;
    this.pendingSteering = text;
    if (!connection.send({ type: "sendFlowSteering", text })) {
      this.pendingSteering = null;
    }
  }

  dismissBlocker(blocker: FlowBlocker): void {
    connection.send({ type: "dismissFlowBlocker", id: blocker.id });
  }

  /** Dispatches one answer; false when nothing left the page. The draft and
   *  its question stay until a frame or snapshot shows the server took the
   *  answer, exactly as `sendSteering` keeps its note until the confirming
   *  steering list, so a refusal never discards the operator's words. */
  answerQuestion(pending: RunQuestion, value: string, target: AnswerTarget): boolean {
    const trimmed = value.trim();
    if (trimmed.length === 0) return false;
    if (!connection.send({ type: "flowAnswer", id: pending.id, value: trimmed, target })) {
      return false;
    }
    this.pendingAnswer = { target, id: String(pending.id) };
    return true;
  }

  /** The question a target still shows, as its own frame last reported it. */
  #pendingQuestion(target: AnswerTarget): RunQuestion | null {
    if (target === "goal") return this.goalCreation?.question ?? null;
    if (target === "conversation") return this.conversation?.question ?? null;
    return this.question;
  }

  /** Settles a dispatched answer once the server no longer reports its
   *  question: the draft belongs to an answer the server took. A refused
   *  `flowAnswer` leaves the question in place, so the draft survives it. */
  #settleAnswer(): void {
    const sent = this.pendingAnswer;
    if (sent === null) return;
    const question = this.#pendingQuestion(sent.target);
    if (question !== null && String(question.id) === sent.id) return;
    this.pendingAnswer = null;
    this.answers[sent.target] = "";
    writeStoredDraft(null);
  }

  /** Settles a dispatched conclusion once the board frame appends it: the
   *  draft belongs to a conclusion the server took. The frame must differ from
   *  the board the dispatch captured, so an earlier section with the same text
   *  never confirms a later dispatch of it. */
  #settleConclusion(text: string): void {
    const sent = this.pendingConclusion;
    if (sent === null || text === sent.board) return;
    if (!text.includes(sent.text)) return;
    this.pendingConclusion = null;
    this.conclusionDraft = "";
  }

  /** Settles a dispatched note once the server's note list carries it: the
   *  draft belongs to a note the server took. Both the `flowSteering` frame
   *  and a reconnect snapshot install that list, so a frame lost to the
   *  reconnect never leaves the sent note in the composer for a second send.
   *  A list without that exact text keeps the draft, so a refused or still
   *  undelivered send keeps the operator's words. */
  #settleSteering(): void {
    const pending = this.pendingSteering;
    if (pending === null) return;
    if (!this.steering.some((note) => note.text === pending)) return;
    this.pendingSteering = null;
    this.steeringDraft = "";
  }

  /** Settles a dispatched conversation message once the conversation ends with
   *  that developer message: the server appends only what it accepted, so the
   *  draft was delivered. An agent reply or another text never confirms it. */
  #settleConversation(messages: FlowConversation["messages"]): void {
    const sent = this.pendingConversation;
    if (sent === null) return;
    const last = messages[messages.length - 1];
    if (last === undefined || last.role !== "developer" || last.text !== sent.text) return;
    this.pendingConversation = null;
    if (this.conversationDraft === sent.text) this.conversationDraft = "";
  }

  /** Dispatches the conversation message; false when nothing left the page.
   *  The draft stays until a frame shows the server took it, exactly as
   *  `sendSteering` keeps its note until the confirming steering frame. */
  sendConversation(): boolean {
    const text = this.conversationDraft;
    if (text.trim().length === 0) return false;
    this.pendingConversation = { text };
    if (!connection.send({ type: "sendFlowConversation", text })) {
      this.pendingConversation = null;
      return false;
    }
    return true;
  }

  /** Dispatches the conclusion; false when nothing left the page. The draft and
   *  its board survive until the `flowDecisionBoard` frame that appends it, exactly
   *  as `sendSteering` keeps its note until the confirming steering frame. */
  sendConclusion(): boolean {
    const text = this.conclusionDraft;
    if (text.trim().length === 0) return false;
    this.pendingConclusion = { text, board: this.decisionBoard };
    if (!connection.send({ type: "sendFlowConclusion", text })) {
      this.pendingConclusion = null;
      return false;
    }
    return true;
  }

  closeConversation(): void {
    connection.send({ type: "closeFlowDecision" });
  }

  selectPr(number: number): void {
    this.selectedPr = number;
  }

  retryPr(number?: number): void {
    const target = number ?? this.activePr?.number;
    connection.send(
      target === undefined ? { type: "retryFlowPr" } : { type: "retryFlowPr", number: target },
    );
  }

  markPrReady(number?: number): void {
    const target = number ?? this.activePr?.number;
    connection.send(
      target === undefined
        ? { type: "markFlowPrReady" }
        : { type: "markFlowPrReady", number: target },
    );
  }

  mergePr(number?: number): void {
    const target = number ?? this.activePr?.number;
    connection.send(
      target === undefined ? { type: "mergeFlowPr" } : { type: "mergeFlowPr", number: target },
    );
  }

  handleEvent(message: Message): void {
    const type = message.type;

    if (type === "flowSnapshot" && isObject(message)) {
      this.applySnapshot(message as unknown as FlowSnapshot);
      return;
    }
    if (type === "flowGoalStarted") {
      this.goalCreation = { activity: [], question: null };
      this.goalCreationStartedAt = new Date().toISOString();
      this.goalBrief = "";
      this.errorMessage = null;
      this.#settleAnswer();
      this.#restoreDraft();
      return;
    }
    if (type === "flowGoalStopped") {
      this.goalCreation = null;
      this.goalCreationStartedAt = null;
      writeStoredDraft(null);
      if (message.completed === true && typeof message.text === "string") {
        this.goal = message.text;
      }
      this.#settleAnswer();
      return;
    }
    if (type === "flowActivity" && typeof message.text === "string") {
      const append = message.append === true;
      if (this.goalCreation !== null) {
        this.goalCreation = {
          ...this.goalCreation,
          activity: appendLine(this.goalCreation.activity, message.text, append),
        };
      } else {
        this.activity = appendLine(this.activity, message.text, append);
        writeStoredActivity(this.sessionId, this.activity);
      }
      return;
    }
    if (
      type === "flowQuestion" &&
      (typeof message.id === "string" || typeof message.id === "number") &&
      typeof message.message === "string" &&
      Array.isArray(message.options)
    ) {
      const pending = {
        id: message.id,
        message: message.message,
        options: message.options,
      } as RunQuestion;
      if (message.target === "goal") {
        this.goalCreation = {
          activity: this.goalCreation?.activity ?? [],
          question: pending,
          error: this.goalCreation?.error ?? null,
        };
      } else if (message.target === "conversation") {
        if (this.conversation !== null) this.conversation = { ...this.conversation, question: pending };
      } else {
        this.question = pending;
      }
      if (message.target === "goal") this.#restoreDraft();
      this.#settleAnswer();
      return;
    }
    if (type === "flowNotice" && typeof message.message === "string") {
      this.notice = message.message;
      this.noticeMessage = message.message;
      notifications.push("Flow", "notice", message.message);
      return;
    }
    if (type === "flowImplementationStarted") {
      this.status = "running";
      writeStoredActivity(this.sessionId, []);
      this.activity = [];
      this.implementationStartedAt = new Date().toISOString();
      if (typeof message.sessionId === "string") this.sessionId = message.sessionId;
      writeStoredActivity(this.sessionId, []);
      if (typeof message.worktree === "string") this.worktree = message.worktree;
      if (typeof message.branch === "string") this.branch = message.branch;
      if (typeof message.baseRevision === "string") this.baseRevision = message.baseRevision;
      return;
    }
    if (type === "flowStopped") {
      if (this.status !== "merged") this.status = "stopped";
      this.question = null;
      this.implementationStartedAt = null;
      this.#settleAnswer();
      return;
    }
    if (type === "flowError" && typeof message.message === "string") {
      this.errorMessage = message.message;
      notifications.push("Flow", "error", message.message);
      return;
    }
    if (type === "flowFiles" && Array.isArray(message.files)) {
      this.files = message.files as FlowFile[];
      return;
    }
    if (type === "flowDecisions" && Array.isArray(message.decisions)) {
      this.decisions = message.decisions as FlowDecision[];
      return;
    }
    if (type === "flowSteering" && Array.isArray(message.notes)) {
      this.steering = message.notes as FlowSteeringNote[];
      this.#settleSteering();
      return;
    }
    if (type === "flowDecisionBoard" && typeof message.text === "string") {
      this.decisionBoard = message.text;
      this.#settleConclusion(message.text);
      return;
    }
    if (type === "flowCheckpoints" && Array.isArray(message.checkpoints)) {
      this.checkpoints = message.checkpoints as FlowCheckpoint[];
      return;
    }
    if (type === "flowVerification") {
      this.verification = (message.verification ?? null) as FlowVerification | null;
      return;
    }
    if (type === "flowBlockers" && Array.isArray(message.blockers)) {
      this.blockers = message.blockers as FlowBlocker[];
      return;
    }
    if (type === "flowPrs" && Array.isArray(message.prs)) {
      this.prs = message.prs as FlowPr[];
      if (
        this.selectedPr !== null &&
        !this.prs.some((pr) => pr.number === this.selectedPr)
      ) {
        this.selectedPr = null;
      }
      return;
    }
    if (type === "flowPr") {
      this.pr = (message.pr ?? null) as FlowPr | null;
      if (this.pr !== null) {
        const index = this.prs.findIndex((row) => row.number === this.pr?.number);
        if (index >= 0) {
          this.prs = this.prs.map((row, at) => (at === index ? (this.pr as FlowPr) : row));
        } else {
          this.prs = [...this.prs, this.pr];
        }
      }
      return;
    }
    if (type === "flowConversationStarted" && typeof message.decisionId === "string") {
      this.conversationStartedAt = new Date().toISOString();
      this.conversation = {
        decisionId: message.decisionId,
        messages: [],
        activity: [],
        question: null,
      };
      this.conversationDraft = "";
      this.conclusionDraft = "";
      this.pendingConclusion = null;
      this.pendingConversation = null;
      this.#settleAnswer();
      return;
    }
    if (
      type === "flowConversationStopped" &&
      this.conversation !== null &&
      message.decisionId === this.conversation.decisionId
    ) {
      this.conversation = null;
      this.conversationStartedAt = null;
      this.#settleAnswer();
      return;
    }
    if (
      type === "flowConversationMessage" &&
      this.conversation !== null &&
      (message.role === "developer" || message.role === "agent") &&
      typeof message.text === "string"
    ) {
      this.conversation = {
        ...this.conversation,
        messages: [...this.conversation.messages, { role: message.role, text: message.text }],
      };
      this.#settleConversation(this.conversation.messages);
      return;
    }
    if (
      type === "flowConversationActivity" &&
      this.conversation !== null &&
      typeof message.text === "string"
    ) {
      this.conversation = {
        ...this.conversation,
        activity: appendLine(this.conversation.activity, message.text, message.append === true),
      };
      return;
    }
    if (
      type === "flowConversationQuestion" &&
      this.conversation !== null &&
      (typeof message.id === "string" || typeof message.id === "number") &&
      typeof message.message === "string" &&
      Array.isArray(message.options)
    ) {
      this.conversation = {
        ...this.conversation,
        question: {
          id: message.id,
          message: message.message,
          options: message.options,
        } as RunQuestion,
      };
      this.#settleAnswer();
    }
  }
}

export const flow = new FlowStore();
