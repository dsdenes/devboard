/**
 * The server-restart handoff: the page's request, the answer that settles it,
 * and the watch that reloads once a replacement answers under a new pid.
 *
 * It reads and writes the two transport endpoints a handoff needs (`/ready`
 * and the restart route), keeps the restart fields, and tells the connection
 * store when to reconnect or report. The connection store owns the transport
 * lifecycle and delegates every restart decision here.
 */

import {
  answeringPid,
  readResource,
  replacementAnswers,
  restartServer,
  type Envelope,
} from "./rest-transport";
import { versionOf } from "./version-frame";

/** What the handoff asks the connection store to do on its behalf. */
export interface RestartHooks {
  /** Records one error line and pushes its `Server` notification. */
  report(message: string): void;
  /** Reconnects the transport after a watch that found no replacement. */
  reconnect(): void;
  /** Drops every pending surface action when a restart begins. */
  resetActions(): void;
}

export class RestartHandoff {
  /** True from the request until its answer or the replacement's frame. */
  restarting = $state(false);
  /** True while the page waits for a replacement to answer. */
  awaitingRestart = $state(false);
  /**
   * Bumped by every answer the restart request itself carries: an `error`
   * frame naming the refusal, or a thrown transport failure. Those refusals
   * never produce a version frame, so a control latches on this revision to
   * leave its busy word when the request's own answer arrives.
   */
  restartAnswerRevision = $state(0);

  /** True while one replacement watch runs; a later frame joins it. */
  #watch = false;
  /** The pid that answered before the restart; the replacement's differs. */
  #pid: number | null = null;

  constructor(private readonly hooks: RestartHooks) {}

  requestRestart(): void {
    if (this.restarting) return;
    this.hooks.resetActions();
    this.restarting = true;
    this.awaitingRestart = true;
    this.#pid = null;
    void this.#performRestart();
  }

  /**
   * A pushed frame says the server is handing off: join the watch. A frame
   * that arrives before any request starts it too, because the frame itself is
   * the server's answer.
   */
  noticeRestarting(): void {
    this.awaitingRestart = true;
    this.restarting = true;
    this.startRestartWatch();
  }

  /** Settles the handoff a reported error interrupted, when one is running. */
  settle(): void {
    if (!this.restarting) return;
    this.awaitingRestart = false;
    this.restarting = false;
  }

  /** Records one `error` frame; a restart in flight is settled by it. */
  report(message: string): void {
    this.hooks.report(message);
    this.settle();
  }

  /** Settles the handoff with the failure a replacement frame reports. */
  fail(message: string): void {
    this.awaitingRestart = false;
    this.restarting = false;
    this.hooks.report(message);
  }

  /**
   * One operator restart: record the pid that answered, ask the server for the
   * replacement, and watch for the handoff. The request's own answer settles
   * the control: an `error` frame names a refusal, and a thrown transport
   * failure names itself, so either one ends the busy word at once instead of
   * leaving the page to infer an answer the answer already carried. Only an
   * answer naming no failure starts the handoff watch, whose 30-second notice
   * is the one a replacement that never answers shows.
   */
  async #performRestart(): Promise<void> {
    this.#pid = await answeringPid();
    if (!this.restarting) return;
    let frames: Envelope[];
    try {
      frames = await restartServer();
    } catch (error) {
      this.#answerRestart(error instanceof Error ? error.message : String(error));
      return;
    }
    const refusal = frames.find(
      (frame) => frame.type === "error" && typeof frame.message === "string",
    );
    if (refusal !== undefined) {
      this.#answerRestart(refusal.message as string);
      return;
    }
    this.restartAnswerRevision += 1;
    this.startRestartWatch();
  }

  /** Settles one restart request whose answer names a failure. */
  #answerRestart(message: string): void {
    this.restarting = false;
    this.awaitingRestart = false;
    this.restartAnswerRevision += 1;
    this.hooks.report(message);
  }

  /** Starts the handoff watch once; every later frame joins the running one. */
  startRestartWatch(): void {
    if (this.#watch) return;
    this.#watch = true;
    void this.#waitForRestart().finally(() => {
      this.#watch = false;
    });
  }

  /**
   * Waits for the replacement to answer `/ready` under a pid other than the
   * pre-restart one. `/ready` answers from whichever process holds the port,
   * so an answer from the process being replaced is not the handoff: the watch
   * reloads only once the answering pid changes. A version frame naming a
   * replacement failure clears `restarting`, which ends the watch with no
   * reload and reports the failure through the frame handler.
   *
   * The page has no socket, so a failure the server recorded after the last
   * version poll would reach the page only on the next poll, which runs on the
   * same 30 seconds as this deadline. Before the watch reports its timeout it
   * reads `/version` once: a recorded failure is the outcome, and only a
   * server that names none did not answer.
   */
  async #waitForRestart(): Promise<void> {
    const before = this.#pid ?? (await answeringPid());
    this.#pid = before;
    const deadline = Date.now() + 30_000;
    while (this.restarting && Date.now() < deadline) {
      if (await replacementAnswers(before)) {
        location.reload();
        return;
      }
      const retry = Promise.withResolvers<void>();
      setTimeout(retry.resolve, 250);
      await retry.promise;
    }
    if (!this.restarting) return;
    const failure = await this.#recordedReplacementFailure();
    if (!this.restarting) return;
    this.fail(failure ?? "The replacement did not answer within 30 seconds.");
    this.hooks.reconnect();
  }

  /**
   * The replacement failure the server holds, or `null` when it names none.
   * A read that cannot reach the server reports no failure: the watch's own
   * timeout is then the answer.
   */
  async #recordedReplacementFailure(): Promise<string | null> {
    let frames: Envelope[];
    try {
      frames = await readResource({ type: "getVersion" });
    } catch {
      return null;
    }
    for (const frame of frames) {
      const projection = versionOf(frame);
      if (projection !== null && projection.replacement !== null) {
        return projection.replacement.error;
      }
    }
    return null;
  }
}
