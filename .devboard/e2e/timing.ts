/**
 * Waiting and pacing for the suite's polling assertions.
 */

export async function waitFor<T>(
  label: string,
  produce: () => T | Promise<T>,
  timeoutMs: number,
  intervalMs = 200,
): Promise<T> {
  const started = Date.now();
  let last: unknown = null;
  while (Date.now() - started < timeoutMs) {
    try {
      const value = await produce();
      if (value !== null && value !== undefined && value !== false) return value;
    } catch (error) {
      last = error;
    }
    const { promise, resolve } = Promise.withResolvers<void>();
    setTimeout(resolve, intervalMs);
    await promise;
  }
  throw new Error(
    `${label} did not settle within ${timeoutMs} ms${last === null ? "" : `: ${String(last)}`}`,
  );
}

export function sleep(ms: number): Promise<void> {
  const { promise, resolve } = Promise.withResolvers<void>();
  setTimeout(resolve, ms);
  return promise;
}
