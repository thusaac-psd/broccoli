// What this browser ran into, for the operations view: a page crash, a
// request the server failed or never answered, a stretch without a
// connection, an outdated copy of the app. Operators see who is affected
// without walking to the room, and whether it is many contestants at once
// (the network, the platform) or one machine.
//
// It also keeps the steps that led up to now (the pages opened, the controls
// clicked, the requests that failed), which a user's own report attaches so
// staff can retrace what happened. What the user typed is never a step.
//
// The tracker is plain state with no I/O: the watcher component feeds it
// what happens and sends what it decides to report. Time is passed in
// (`performance.now()` milliseconds), so the rules are tested without a
// clock.

export type ClientIssueKind =
  | 'crash'
  | 'request_failed'
  | 'connection_lost'
  | 'outdated'
  | 'report';

export interface IssueDetail {
  page?: string;
  request?: string;
  status?: number | null;
  offline_secs?: number;
  stack?: string;
  steps?: Step[];
}

export type StepKind =
  | 'navigate'
  | 'click'
  | 'field'
  | 'editor'
  | 'request_failed'
  | 'crash'
  | 'connection_lost'
  | 'outdated';

/** One step of what led up to a report, as it attaches them. */
export interface Step {
  kind: StepKind;
  /** The page's path, the control's name, the request, the error. */
  label: string;
  /** A failed request's status; null when the server never answered. */
  status?: number | null;
  /** How many times it happened in a row, when more than once. */
  times?: number | null;
  secs_ago: number;
}

/** What a click was on, as a step names it. */
export interface ClickTarget {
  kind: 'click' | 'field' | 'editor';
  label: string;
}

export interface IssueToSend {
  kind: ClientIssueKind;
  summary: string;
  detail: IssueDetail;
}

/** One report per fingerprint per this long: the server folds repeats too. */
export const RESEND_AFTER_MS = 60_000;
/** A stretch without the server this long is reported once it is back. */
export const OFFLINE_REPORT_MS = 5_000;
/** Steps a report attaches, and how far back. */
export const STEPS = 30;
export const STEPS_WINDOW_MS = 10 * 60_000;
/** Pending reports kept while they cannot be sent. */
export const PENDING_LIMIT = 20;

interface Noted {
  kind: StepKind;
  label: string;
  status?: number | null;
  times: number;
  at: number;
}

/**
 * A request as operators read it, method and path with every number made
 * `:id` and the API's base path left out: `POST /problems/:id/submissions`.
 * The query is dropped; it may carry what a contestant typed.
 */
export function describeRequest(
  method: string,
  url: string,
  apiBase: string,
): string {
  let path: string;
  try {
    path = new URL(url, 'http://local').pathname;
  } catch {
    path = url.split('?')[0] ?? url;
  }
  const base = new URL(apiBase, 'http://local').pathname.replace(/\/$/, '');
  if (base && path.startsWith(`${base}/`)) path = path.slice(base.length);
  const normalized = path
    .split('/')
    .map((part) => (/^\d+$/.test(part) ? ':id' : part))
    .join('/');
  return `${method.toUpperCase()} ${normalized}`;
}

/** The contest a page belongs to, from its path. */
export function contestOfPage(pathname: string): number | undefined {
  const match = /^\/contests\/(\d+)(?:\/|$)/.exec(pathname);
  return match ? Number(match[1]) : undefined;
}

export class ClientIssueTracker {
  private trail: Noted[] = [];
  private lastSent = new Map<string, number>();
  private offlineSince: number | null = null;
  private pending: IssueToSend[] = [];

  /** The steps that led up to `now`, oldest first, as a report attaches
   * them. */
  steps(now: number): Step[] {
    return this.trail
      .filter((e) => now - e.at <= STEPS_WINDOW_MS)
      .slice(-STEPS)
      .map((e) => ({
        kind: e.kind,
        label: e.label,
        ...(e.kind === 'request_failed' && { status: e.status ?? null }),
        ...(e.times > 1 && { times: e.times }),
        secs_ago: Math.max(0, Math.round((now - e.at) / 1000)),
      }));
  }

  /** The user opened a page: its path, never its query, which may carry
   * what they typed. */
  navigated(pathname: string, now: number): void {
    const last = this.trail.at(-1);
    if (last?.kind === 'navigate' && last.label === pathname) return;
    this.step('navigate', pathname, now);
  }

  /** Forgets the steps, so one user's never reach the next user's report. */
  forgetSteps(): void {
    this.trail = [];
  }

  /** The user clicked a control or into a field ([`describeClick`]). */
  clicked(target: ClickTarget, now: number): void {
    this.step(target.kind, target.label, now);
  }

  /** Reports waiting to be sent, taken out of the tracker. */
  takePending(): IssueToSend[] {
    const taken = this.pending;
    this.pending = [];
    return taken;
  }

  /** Puts back issues the server did not take (it was unreachable or
   * failing), ahead of those noted since, keeping the newest within
   * [`PENDING_LIMIT`]. */
  giveBack(issues: readonly IssueToSend[]) {
    this.pending = [...issues, ...this.pending].slice(-PENDING_LIMIT);
  }

  /** A request settled: `status` null when the server never answered. */
  requestSettled(
    request: string,
    status: number | null,
    page: string,
    now: number,
  ): void {
    if (status === null || status >= 400) {
      this.step('request_failed', request, now, status);
    }
    if (status === null) {
      this.offlineSince ??= now;
      return;
    }
    if (this.offlineSince !== null) {
      const offlineMs = now - this.offlineSince;
      this.offlineSince = null;
      if (offlineMs >= OFFLINE_REPORT_MS) {
        const secs = Math.round(offlineMs / 1000);
        this.queue(
          'connection_lost',
          'offline',
          request,
          { page, offline_secs: secs, request },
          now,
        );
      }
    }
    if (status >= 500) {
      this.queue(
        'request_failed',
        request,
        `${request} ${Math.floor(status / 100)}xx`,
        { page, request, status },
        now,
      );
    }
  }

  /** The browser itself says it went offline or came back. */
  browserOffline(now: number): void {
    this.offlineSince ??= now;
    this.step('connection_lost', '', now);
  }

  /** An error the app did not handle. */
  crashed(
    message: string,
    stack: string | undefined,
    page: string,
    now: number,
  ) {
    this.step('crash', message, now);
    this.queue('crash', message, message, { page, stack }, now);
  }

  /** An error the app did not handle that does not mean the page broke
   * (`lib/benign-errors`): a step a user's own report shows, never raised
   * to operators as a crash. */
  erredMinor(message: string, now: number) {
    this.step('crash', message, now);
  }

  /** The app's code no longer matches what the server serves. */
  outdated(page: string, now: number) {
    this.step('outdated', '', now);
    this.queue('outdated', 'outdated', 'outdated', { page }, now);
  }

  /** The user's own report, with the steps that led up to it (taken when
   * they opened the report, so the report itself is not one). */
  report(message: string, page: string, steps: Step[]): IssueToSend {
    return {
      kind: 'report',
      summary: message,
      detail: { page, steps },
    };
  }

  /** Notes a step; one that repeats the last counts it instead. */
  private step(
    kind: StepKind,
    label: string,
    now: number,
    status?: number | null,
  ) {
    const last = this.trail.at(-1);
    if (
      last &&
      last.kind === kind &&
      last.label === label &&
      last.status === status
    ) {
      last.times += 1;
      last.at = now;
      return;
    }
    this.trail.push({ kind, label, status, times: 1, at: now });
    if (this.trail.length > STEPS * 2) {
      this.trail.splice(0, this.trail.length - STEPS * 2);
    }
  }

  private queue(
    kind: ClientIssueKind,
    summary: string,
    fingerprint: string,
    detail: IssueDetail,
    now: number,
  ) {
    const key = `${kind} ${fingerprint}`;
    const last = this.lastSent.get(key);
    if (last !== undefined && now - last < RESEND_AFTER_MS) return;
    this.lastSent.set(key, now);
    this.pending.push({ kind, summary, detail });
    if (this.pending.length > PENDING_LIMIT) this.pending.shift();
  }
}
