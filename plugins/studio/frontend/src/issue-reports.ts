/**
 * What a screen tells Operations about its own page going wrong: each
 * condition once when it starts, and again only after it has cleared and
 * come back, no sooner than a wait that doubles with every report of it.
 * A page whose network flaps sends a handful of reports, not a stream.
 * Nothing here draws: a report never shows on air.
 */

export interface Issue {
  /** What went wrong, in one word the server keeps it by. */
  condition: string;
  summary: string;
  detail?: string;
}

/** The first wait before a condition is reported again; it doubles with
    every report of it, up to `MOST_WAIT_MS`. */
export const FIRST_WAIT_MS = 30_000;
export const MOST_WAIT_MS = 15 * 60_000;
/** The wait before a report that did not go through is tried again; it
    doubles with every try, up to `MOST_RETRY_MS`. */
export const FIRST_RETRY_MS = 5_000;
export const MOST_RETRY_MS = 2 * 60_000;
/** Reports kept waiting to go out; past that, the oldest is dropped. */
export const MOST_WAITING = 10;

/** How a send ended: `sent` (or refused for good), or `retry` later. */
export type Sent = 'sent' | 'retry';

interface Standing {
  active: boolean;
  /** Reports of it sent so far. */
  reports: number;
  /** When it may be reported again. */
  nextAt: number;
  /** Raised while waiting: reported once the wait is over, if it still
      stands then. */
  due: Issue | null;
}

interface Outgoing {
  issue: Issue;
  tries: number;
  at: number;
}

export class IssueReports {
  private readonly conditions = new Map<string, Standing>();
  private queue: Outgoing[] = [];
  private sending = false;
  private readonly send: (issue: Issue) => Promise<Sent>;
  private readonly now: () => number;

  constructor(send: (issue: Issue) => Promise<Sent>, now: () => number) {
    this.send = send;
    this.now = now;
  }

  /** `issue` stands now. Reported if it was not standing and its wait is
      over; otherwise once the wait is over, if it still stands. */
  raise(issue: Issue): void {
    const standing = this.conditions.get(issue.condition) ?? {
      active: false,
      reports: 0,
      nextAt: 0,
      due: null,
    };
    this.conditions.set(issue.condition, standing);
    if (standing.active) return;
    standing.active = true;
    if (this.now() >= standing.nextAt) this.report(standing, issue);
    else standing.due = issue;
  }

  /** `condition` no longer stands: a later `raise` is news again. */
  clear(condition: string): void {
    const standing = this.conditions.get(condition);
    if (!standing) return;
    standing.active = false;
    standing.due = null;
  }

  /** Something that happens once (a crash): raised and cleared at once. */
  once(issue: Issue): void {
    this.raise(issue);
    this.clear(issue.condition);
  }

  /** Reports what has become due and retries what did not go through.
      Call it every few seconds. */
  async tick(): Promise<void> {
    const now = this.now();
    for (const standing of this.conditions.values()) {
      if (standing.due && standing.active && now >= standing.nextAt) {
        const issue = standing.due;
        standing.due = null;
        this.report(standing, issue);
      }
    }
    if (this.sending) return;
    this.sending = true;
    try {
      while (true) {
        const next = this.queue.find((o) => o.at <= this.now());
        if (!next) break;
        let sent: Sent;
        try {
          sent = await this.send(next.issue);
        } catch {
          sent = 'retry';
        }
        if (sent === 'sent') {
          this.queue = this.queue.filter((o) => o !== next);
        } else {
          next.tries += 1;
          next.at =
            this.now() +
            Math.min(FIRST_RETRY_MS * 2 ** (next.tries - 1), MOST_RETRY_MS);
          break;
        }
      }
    } finally {
      this.sending = false;
    }
  }

  /** Reports waiting to go out, oldest first. */
  waiting(): readonly Issue[] {
    return this.queue.map((o) => o.issue);
  }

  private report(standing: Standing, issue: Issue): void {
    standing.reports += 1;
    standing.nextAt =
      this.now() +
      Math.min(FIRST_WAIT_MS * 2 ** (standing.reports - 1), MOST_WAIT_MS);
    // A newer report of the same condition replaces one still waiting.
    this.queue = this.queue.filter(
      (o) => o.issue.condition !== issue.condition,
    );
    this.queue.push({ issue, tries: 0, at: this.now() });
    if (this.queue.length > MOST_WAITING) this.queue.shift();
  }
}
