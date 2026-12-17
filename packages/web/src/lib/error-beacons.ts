// Which of a page's error reports go to the server's error log
// (`POST /telemetry/errors`). A page in an error loop raises the same error
// many times a second; every report of it would reach the server, from every
// seat on the floor. Each error goes out once a minute at most, with how many
// times it happened again since, and a page sends a bounded number a minute
// in all. The server caps what one address sends too.

/** One report of an error per this long; repeats are counted meanwhile. */
export const RESEND_AFTER_MS = 60_000;
/** Reports one page sends per `PAGE_WINDOW_MS`, all errors together. */
export const PAGE_LIMIT = 10;
export const PAGE_WINDOW_MS = 60_000;
/** Errors remembered; past that, the one seen longest ago is forgotten. */
export const KEPT = 100;

interface Seen {
  sentAt: number;
  /** Times it happened since it was last sent. */
  repeats: number;
}

export class ErrorBeacons {
  private readonly seen = new Map<string, Seen>();
  private windowStart = -Infinity;
  private sentInWindow = 0;

  /**
   * An error happened at `now`. Returns how many repeats to report with it
   * when it is to be sent now, or `null` when it is only counted.
   */
  take(key: string, now: number): number | null {
    const seen = this.seen.get(key);
    if (seen && now - seen.sentAt < RESEND_AFTER_MS) {
      seen.repeats += 1;
      return null;
    }
    if (now - this.windowStart >= PAGE_WINDOW_MS) {
      this.windowStart = now;
      this.sentInWindow = 0;
    }
    if (this.sentInWindow >= PAGE_LIMIT) {
      // Counted on what is already known; a new error waits for the next
      // window, when it happens again.
      if (seen) seen.repeats += 1;
      return null;
    }
    this.sentInWindow += 1;
    const repeats = seen?.repeats ?? 0;
    // Re-inserted, so the map's order is the order errors were last sent.
    this.seen.delete(key);
    this.seen.set(key, { sentAt: now, repeats: 0 });
    if (this.seen.size > KEPT) {
      const oldest = this.seen.keys().next().value;
      if (oldest !== undefined) this.seen.delete(oldest);
    }
    return repeats;
  }
}

/** What makes two reports the same error. */
export function errorKey(message: string, url: string | undefined): string {
  return `${message}\n${url ?? ''}`;
}
