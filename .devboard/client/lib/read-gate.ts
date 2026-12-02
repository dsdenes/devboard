/**
 * The origin connections the page's own reads may hold.
 *
 * A browser opens six connections to one origin and queues every request past
 * them in dispatch order. The plan mounts one read per resource a surface
 * shows, and every cadenced read starts on its own interval, so one page open
 * or one tick can occupy every connection in front of the command the operator
 * waits on. The page's own reads therefore share three slots; the other three
 * stay free for an operator command and the bundle.
 *
 * A slot is held for one request and handed straight to the next waiting read,
 * so a read that answered or failed never leaves the gate a slot short. A
 * one-shot document read the operator just opened queues ahead of the
 * background refreshes, so it is served as soon as a slot frees.
 */

/** Origin connections the page's own reads may hold. */
export const PAGE_READ_LIMIT = 3;

export class ReadGate {
  readonly #limit: number;
  #inFlight = 0;
  #priority: Array<() => void> = [];
  #waiting: Array<() => void> = [];

  constructor(limit: number) {
    if (!Number.isInteger(limit) || limit < 1) {
      throw new Error(`A read gate needs a positive whole limit, not ${limit}.`);
    }
    this.#limit = limit;
  }

  /** The reads holding a slot right now. */
  get inFlight(): number {
    return this.#inFlight;
  }

  /** The reads waiting for a slot. */
  get waiting(): number {
    return this.#priority.length + this.#waiting.length;
  }

  /**
   * Runs one read under a slot. The slot is taken before the request starts,
   * so a read leaves only once it owns a connection, and it is given back when
   * the read answers or fails. A priority read is a one-shot document a
   * surface shows as it opens; it queues ahead of the background refreshes.
   */
  async run<T>(read: () => Promise<T>, options: { priority?: boolean } = {}): Promise<T> {
    await this.#acquire(options.priority === true);
    try {
      return await read();
    } finally {
      this.#release();
    }
  }

  #acquire(priority: boolean): Promise<void> {
    if (this.#inFlight < this.#limit) {
      this.#inFlight += 1;
      return Promise.resolve();
    }
    const { promise, resolve } = Promise.withResolvers<void>();
    (priority ? this.#priority : this.#waiting).push(resolve);
    return promise;
  }

  #release(): void {
    const next = this.#priority.shift() ?? this.#waiting.shift();
    if (next === undefined) {
      this.#inFlight -= 1;
      return;
    }
    // The slot transfers with the wake-up: the slot count stays unchanged and
    // a read that starts in between cannot take it.
    next();
  }
}
