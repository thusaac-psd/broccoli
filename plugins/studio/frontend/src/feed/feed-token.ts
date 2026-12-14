// The feed token a page shows the relay to watch team feeds: one at a time,
// asked for with the page's broadcast key, used until it is near its end.

/** What the token route answers. */
export interface IssuedToken {
  token: string;
  expires_in_secs: number;
}

/** A token is asked for again this long before it expires. */
export const RENEW_BEFORE_MS = 120_000;

/**
 * Hands out the current feed token, asking `issue` for a new one only when
 * there is none or it is within `RENEW_BEFORE_MS` of its end; asks made
 * together share one request. `now` is a monotonic clock in milliseconds.
 */
export class FeedTokens {
  private token: string | null = null;
  private until = 0;
  private asking: Promise<string | null> | null = null;
  private readonly issue: () => Promise<IssuedToken>;
  private readonly now: () => number;

  constructor(issue: () => Promise<IssuedToken>, now: () => number) {
    this.issue = issue;
    this.now = now;
  }

  /** The token to send, or null when none could be had. */
  get(): Promise<string | null> {
    if (this.token && this.now() < this.until - RENEW_BEFORE_MS) {
      return Promise.resolve(this.token);
    }
    this.asking ??= (async () => {
      const asked = this.now();
      try {
        const issued = await this.issue();
        this.token = issued.token;
        this.until = asked + issued.expires_in_secs * 1000;
        return this.token;
      } catch {
        this.token = null;
        return null;
      } finally {
        this.asking = null;
      }
    })();
    return this.asking;
  }
}
