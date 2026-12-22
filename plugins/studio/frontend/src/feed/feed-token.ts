// The feed token a page shows the relay to watch team feeds: one at a time,
// asked for with the page's broadcast key, used until it is near its end.

import type { FeedToken } from '../contract.gen.ts';

/** What the token route answers, as far as it is used here. */
export type IssuedToken = Pick<FeedToken, 'token' | 'expires_in_secs'>;

/** The next token is asked for this long before the current one expires. */
export const RENEW_BEFORE_MS = 120_000;

/**
 * Hands out the current feed token. Within `RENEW_BEFORE_MS` of its end it
 * still serves while `issue` is asked for the next one, so a server that is
 * slow or away for a moment costs no feed; past its end, or before the
 * first, an ask waits for `issue`. Asks made together share one request.
 * `now` is a monotonic clock in milliseconds.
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
    const left = this.until - this.now();
    if (this.token === null || left <= 0) return this.renew();
    if (left <= RENEW_BEFORE_MS) void this.renew();
    return Promise.resolve(this.token);
  }

  /** Asks for the next token: it, or null when it could not be had. */
  private renew(): Promise<string | null> {
    this.asking ??= (async () => {
      const asked = this.now();
      try {
        const issued = await this.issue();
        this.token = issued.token;
        this.until = asked + issued.expires_in_secs * 1000;
        return this.token;
      } catch {
        return null;
      } finally {
        this.asking = null;
      }
    })();
    return this.asking;
  }
}
