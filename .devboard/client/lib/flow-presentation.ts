/**
 * The Flow mode's operator-facing formatting. Every function here is pure over
 * the state its surface already reads, so a display budget or link rule change
 * touches this module alone and the store keeps mirroring frames.
 */

/** The verification output the panel shows, trimmed to its last 2000 characters. */
export function outputTail(output: string): string {
  return output.length > 2000 ? `…${output.slice(-2000)}` : output;
}

/** Whether a pull request URL may become a link. */
export function isHttpUrl(url: string): boolean {
  return url.startsWith("https://") || url.startsWith("http://");
}
