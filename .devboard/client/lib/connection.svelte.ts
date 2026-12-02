import { notifications } from "./notifications.svelte";
import { slowUiAction, type SlowUiActionOrigin } from "./slow-ui-action";
import { REST_OPERATIONS } from "./rest-map";
import { RestartHandoff } from "./connection-restart.svelte";
import { versionOf } from "./version-frame";
import { mutationFor } from "./command-mutations";
import type { Command } from "./rest-transport";
import { frameQueryKey } from "./query-keys";
import { queryClient } from "./query-client";
import type { VersionState } from "./types";

type ConnectionState = "connecting" | "open" | "closed";

interface Envelope {
  type: string;
  [key: string]: unknown;
}

/** A reconnect retry after the transport closed under a live page. */
const RETRY_INTERVAL_MS = 1000;

/** The one reason a request that never answered is reported with. */
const UNREACHABLE = "Could not reach the server.";

/** Commands a surface repeats on a timer; their repeat is never an action. */
const POLL_COMMANDS: Record<string, true> = {
  getVersion: true,
  getMcpTools: true,
  getGoalDrafts: true,
};

function isObject(value: unknown): value is Record<string, unknown> {
  return typeof value === "object" && value !== null;
}

/**
 * A test double stands in for the transport when the test runtime installs a
 * WebSocket-shaped constructor with an `instances` array. Production never
 * creates a command socket: every read is a query and every action a mutation.
 */
interface TestSocket {
  readyState?: number;
  onopen: (() => void) | null;
  onmessage: ((event: { data: string }) => void) | null;
  onerror: (() => void) | null;
  onclose: (() => void) | null;
  send(data: string): void;
  close(): void;
}

type TestSocketConstructor = new (url: string) => TestSocket;

function testSocketConstructor(): TestSocketConstructor | null {
  const candidate = (globalThis as unknown as Record<string, unknown>).WebSocket;
  if (typeof candidate !== "function") return null;
  const instances = (candidate as unknown as { instances?: unknown }).instances;
  if (!Array.isArray(instances)) return null;
  return candidate as unknown as TestSocketConstructor;
}

/**
 * Owns the dashboard's transport lifecycle and every command dispatch.
 *
 * Reads are `createQuery` observers mounted by the surfaces that show the
 * resource, so this store has no scheduler and no request path of its own.
 * Commands go through the app root's mutations. A pushed frame is written into
 * the query cache before the stores project it. Restart decisions belong to
 * `RestartHandoff`, and a `versionState` frame's fields come from its pure
 * projector; this store only stores what they answer and forwards their
 * signals.
 */
export class ConnectionStore {
  state = $state<ConnectionState>("connecting");
  projectPath = $state("");
  version = $state<VersionState | null>(null);
  /**
   * Bumped by every accepted `versionState` frame. A control that waits for the
   * server to answer a command reads this instead of `version`: a failed
   * replacement leaves `running` unchanged because the old process keeps
   * serving, so only the frame's arrival distinguishes an answer from silence.
   */
  versionRevision = $state(0);
  /**
   * Bumped by every refusal frame that names the command it refused. The REST
   * layer names the refused command in its `error` frame, so a control reads
   * the revision of the command it dispatched: its own refusal releases the
   * latch at once, and a refusal of another command never changes it.
   */
  refusals = $state<Record<string, number>>({});
  /** True when the server has a Gitea address for harness-owned reporting. */
  feedbackEnabled = $state(false);
  /** True once a version frame has stated whether reporting is available. */
  feedbackResolved = $state(false);
  upgradePending = $state(false);
  lastError = $state<string | null>(null);

  /** The server-restart handoff; its fields are exposed below. */
  private readonly restart = new RestartHandoff({
    report: (message) => this.report(message),
    reconnect: () => this.connect(),
    resetActions: () => slowUiAction.reset(),
  });

  private transport: TestSocket | undefined;
  private retryTimer: number | undefined;
  private disposed = false;
  private notifiedLoss = false;
  private handlers: Array<(message: Envelope) => void> = [];
  private openHandlers: Array<() => void> = [];
  /** First open is the initial read; later opens are reconnects. */
  private hasOpened = false;

  /** True from the restart request until its answer or the replacement frame. */
  get restarting(): boolean {
    return this.restart.restarting;
  }

  set restarting(value: boolean) {
    this.restart.restarting = value;
  }

  /** True while the page waits for a replacement to answer. */
  get awaitingRestart(): boolean {
    return this.restart.awaitingRestart;
  }

  set awaitingRestart(value: boolean) {
    this.restart.awaitingRestart = value;
  }

  /**
   * Bumped by every answer the restart request itself carries: an `error`
   * frame naming the refusal, or a thrown transport failure. Those refusals
   * never move `versionRevision` — no version frame follows them — so the
   * reload control latches on this revision and leaves its busy word when the
   * request's own answer arrives. A request nothing answers leaves the latch
   * to its ceiling notice.
   */
  get restartAnswerRevision(): number {
    return this.restart.restartAnswerRevision;
  }

  get open(): boolean {
    return this.state === "open";
  }

  /**
   * True while the page may issue reads. A degraded transport still reads:
   * the next answer is what reports the connection live again, so gating the
   * plan on `open` would freeze the page in `Disconnected` and nothing would
   * ever read the recovery.
   */
  get readable(): boolean {
    // `state` is read before the short-circuit on `disposed`: the poll plan's
    // effect tracks this getter, and a getter that skipped the reactive field
    // would leave every query disabled the moment the connection opens.
    const connected = this.state !== "connecting";
    return connected && !this.disposed;
  }

  onMessage(handler: (message: Envelope) => void): void {
    this.handlers.push(handler);
  }

  /**
   * Runs before the state requests below on every open, including reconnects.
   * Stores reconcile operation flags here so a stop reply lost while the page
   * was disconnected cannot leave a control disabled for the session.
   */
  onOpen(handler: () => void): void {
    this.openHandlers.push(handler);
  }

  /**
   * The refusal revision of the commands one control can dispatch. The sum is
   * reactive, so a refusal of either command a toggle dispatches releases its
   * latch, while a refusal of an unrelated command leaves it busy.
   */
  refusalRevision(...commands: readonly string[]): number {
    let revision = 0;
    for (const command of commands) revision += this.refusals[command] ?? 0;
    return revision;
  }

  /**
   * Sends one command. A read re-reads the resource through its mounted query;
   * a command is one `createMutation` that writes its answer into the cache
   * and invalidates the resources it changed. The test runtime may install a
   * transport double, which every send and pushed frame then uses. A refused
   * answer calls `onFailure`, so the store that sent the command can settle it
   * without waiting for an answer frame the failed request never produced.
   */
  send(
    command: unknown,
    origin: SlowUiActionOrigin = "operator",
    onFailure?: (error: Error) => void,
  ): boolean {
    if (this.disposed) return false;
    if (!isObject(command) || typeof command.type !== "string") {
      this.lastError = "This action has no REST operation.";
      notifications.push("Connection", "error", this.lastError);
      return false;
    }
    const operation = REST_OPERATIONS[command.type];
    if (operation === undefined) {
      this.lastError = "This action has no REST operation.";
      notifications.push("Connection", "error", this.lastError);
      return false;
    }
    const envelope = command as Envelope & { type: string };
    const missing = missingPathField(envelope, operation.pathParams);
    if (missing !== null) {
      // An empty path parameter would address no operation: the server would
      // answer it as a missing file and the page as a stale bundle.
      this.lastError = `This action is missing its ${missing}.`;
      notifications.push("Connection", "error", this.lastError);
      return false;
    }
    const resolved = this.#origin(envelope, origin);
    if (this.transport !== undefined) {
      if (this.transport.readyState !== undefined && this.transport.readyState !== 1) {
        this.lastError = "Not connected to the server.";
        notifications.push("Connection", "error", this.lastError);
        return false;
      }
      this.transport.send(JSON.stringify(command));
      slowUiAction.dispatch(command, resolved);
      return true;
    }
    this.lastError = null;
    const action = slowUiAction.dispatch(command, resolved);
    if (operation.method === "GET") {
      void queryClient.refetchQueries({ queryKey: [command.type] });
      action?.complete();
      return true;
    }
    const mutation = mutationFor(command.type);
    if (mutation === undefined) {
      this.lastError = "The command runner is not ready.";
      notifications.push("Connection", "error", this.lastError);
      action?.complete();
      return false;
    }
    mutation.mutate(command as Command, () => action?.complete(), onFailure);
    return true;
  }

  #origin(command: unknown, requested: SlowUiActionOrigin): SlowUiActionOrigin {
    if (this.restarting || this.awaitingRestart || this.state !== "open") return "reconnect";
    if (requested !== "operator") return requested;
    if (typeof command !== "object" || command === null) return "refresh";
    const type = (command as Record<string, unknown>).type;
    return typeof type === "string" && POLL_COMMANDS[type] === true ? "refresh" : "operator";
  }

  connect(): void {
    if (typeof window === "undefined") return;
    this.disposed = false;
    this.state = "connecting";
    const protocol = location.protocol === "https:" ? "wss:" : "ws:";
    const current = testSocketConstructor();
    if (current !== null) {
      const socket = new current(`${protocol}//${location.host}/test-transport`);
      this.transport = socket;
      socket.onopen = () => this.opened();
      socket.onmessage = (event) => {
        let message: unknown;
        try {
          message = JSON.parse(String(event.data));
        } catch {
          return;
        }
        if (!isObject(message) || typeof message.type !== "string") return;
        const frame = message as Envelope;
        // A pushed frame is backend state: it lands in the same cache entry a
        // read of its resource would, then reaches the stores.
        const key = frameQueryKey(frame);
        if (key !== null) queryClient.setQueryData(key, frame);
        this.receiveFrame(frame);
      };
      socket.onerror = () => this.lost();
      socket.onclose = () => {
        this.state = "closed";
        slowUiAction.reset();
        if (this.awaitingRestart) {
          this.restart.startRestartWatch();
          return;
        }
        if (!this.disposed) this.retryTimer = window.setTimeout(() => this.connect(), RETRY_INTERVAL_MS);
      };
      return;
    }
    this.opened();
  }

  /**
   * One open, first connect or reconnect. The mounted queries revalidate when
   * the connection returns; nothing here starts a read of its own.
   */
  private opened(): void {
    this.state = "open";
    this.lastError = null;
    this.notifiedLoss = false;
    this.upgradePending = false;
    const opening: SlowUiActionOrigin = this.hasOpened ? "reconnect" : "initial";
    this.hasOpened = true;
    for (const handler of this.openHandlers) handler();
    // A reconnect revalidates the resources the page still shows; the first
    // open needs no invalidation, because the plan mounts each query enabled
    // and the query's own mount is the read.
    if (opening === "reconnect") void queryClient.invalidateQueries();
  }

  /** A command settled without reaching the server: the connection is lost. */
  noticeTransportFailure(): void {
    this.lastError = UNREACHABLE;
    this.lost();
  }

  /**
   * A read or a command answered: the transport is live again, so the footer
   * stops saying `Disconnected`. Only a degraded state changes, so an ordinary
   * answer costs an interrupted request nothing.
   */
  noticeTransportAnswer(): void {
    if (this.state === "open") return;
    this.state = "open";
    this.notifiedLoss = false;
    if (this.lastError === UNREACHABLE) this.lastError = null;
  }

  private lost(): void {
    if (this.awaitingRestart) return;
    this.lastError = UNREACHABLE;
    // The footer renders `state`, so a transport that physically failed moves
    // it off `open`; reads keep running through `readable`, and the next
    // answer calls `noticeTransportAnswer`.
    this.state = "closed";
    if (!this.notifiedLoss) {
      this.notifiedLoss = true;
      notifications.push("Connection", "warning", "Connection lost. Reconnecting…");
    }
  }

  /** One pushed frame: handle the connection-owned frames, then every store. */
  receiveFrame(frame: Envelope): void {
    this.handle(frame);
    slowUiAction.observe(frame);
    for (const handler of this.handlers) handler(frame);
  }

  private handle(message: Envelope): void {
    if (typeof message.command === "string") {
      // Only a refusal frame names the command it refused, so this is the
      // answer of the control that dispatched it and of no other control.
      this.refusals[message.command] = (this.refusals[message.command] ?? 0) + 1;
    }
    const projection = versionOf(message);
    if (projection !== null) {
      this.version = projection.version;
      this.feedbackEnabled = projection.feedbackEnabled;
      this.feedbackResolved = true;
      this.versionRevision += 1;
      if (projection.upgradePending) this.upgradePending = true;
      if (projection.restartRequested) {
        this.upgradePending = false;
        this.lastError = null;
        this.restart.noticeRestarting();
      } else if (this.awaitingRestart && projection.replacement !== null) {
        // The failure frame is the restart's other outcome: clearing the flags
        // ends the wait and lets a later poll read the version again.
        this.restart.fail(projection.replacement.error);
      }
      return;
    }
    if (message.type === "serverRestarting") {
      slowUiAction.reset();
      this.upgradePending = false;
      this.lastError = null;
      this.restart.noticeRestarting();
      return;
    }
    if (message.type === "upgradePending") {
      this.upgradePending = true;
      notifications.push(
        "Updates",
        "notice",
        "An update is waiting for the current work to finish.",
      );
      return;
    }
    if (message.type === "project" && typeof message.path === "string") {
      this.projectPath = message.path;
      return;
    }
    if (message.type === "error" && typeof message.message === "string") {
      this.restart.report(message.message);
    }
  }

  /** Asks the server for a replacement; the handoff owns the rest. */
  requestRestart(): void {
    this.restart.requestRestart();
  }

  private report(message: string): void {
    this.lastError = message;
    notifications.push("Server", "error", message);
  }

  dispose(): void {
    this.disposed = true;
    this.state = "closed";
    this.hasOpened = false;
    slowUiAction.reset();
    if (this.retryTimer !== undefined) clearTimeout(this.retryTimer);
    this.retryTimer = undefined;
    this.transport?.close();
    this.transport = undefined;
  }
}

/** The first path field a command leaves out, or `null` when it carries all. */
function missingPathField(
  command: Envelope,
  pathParams: ReadonlyArray<readonly [string, string]>,
): string | null {
  for (const [, field] of pathParams) {
    const value = command[field];
    if (typeof value === "number") continue;
    if (typeof value !== "string" || value.length === 0) return field;
  }
  return null;
}

/** Re-exports the REST path helpers the rest of the client used to import here. */
export { resourcePath, requestBody } from "./rest-map";

export const connection = new ConnectionStore();
