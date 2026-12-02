// What this browser ran into, for the operations view: a page crash, a
// request the server failed or never answered, a stretch without a
// connection, an outdated copy of the app. Operators see who is affected
// without walking to the room, and whether it is many contestants at once
// (the network, the platform) or one machine.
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
  recent?: RecentEvent[];
}

export interface RecentEvent {
  kind: ClientIssueKind;
  summary: string;
  secs_ago: number;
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
/** Events a report attaches, and how far back. */
export const RECENT_EVENTS = 10;
export const RECENT_WINDOW_MS = 10 * 60_000;
/** Pending reports kept while they cannot be sent. */
export const PENDING_LIMIT = 20;

interface Noted {
  kind: ClientIssueKind;
  summary: string;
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
  private recent: Noted[] = [];
  private lastSent = new Map<string, number>();
  private offlineSince: number | null = null;
  private pending: IssueToSend[] = [];

  /** What the browser ran into, the latest first, as a report attaches it. */
  recentEvents(now: number): RecentEvent[] {
    return this.recent
      .filter((e) => now - e.at <= RECENT_WINDOW_MS)
      .slice(-RECENT_EVENTS)
      .reverse()
      .map((e) => ({
        kind: e.kind,
        summary: e.summary,
        secs_ago: Math.max(0, Math.round((now - e.at) / 1000)),
      }));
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
    if (status === null) {
      this.offlineSince ??= now;
      this.note('request_failed', request, now);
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
  }

  /** An error the app did not handle. */
  crashed(
    message: string,
    stack: string | undefined,
    page: string,
    now: number,
  ) {
    this.queue('crash', message, message, { page, stack }, now);
  }

  /** The app's code no longer matches what the server serves. */
  outdated(page: string, now: number) {
    this.queue('outdated', 'outdated', 'outdated', { page }, now);
  }

  /** The user's own report, with what the browser ran into before it. */
  report(message: string, page: string, now: number): IssueToSend {
    return {
      kind: 'report',
      summary: message,
      detail: { page, recent: this.recentEvents(now) },
    };
  }

  private note(kind: ClientIssueKind, summary: string, now: number) {
    this.recent.push({ kind, summary, at: now });
    if (this.recent.length > RECENT_EVENTS * 2) {
      this.recent.splice(0, this.recent.length - RECENT_EVENTS * 2);
    }
  }

  private queue(
    kind: ClientIssueKind,
    summary: string,
    fingerprint: string,
    detail: IssueDetail,
    now: number,
  ) {
    this.note(kind, summary, now);
    const key = `${kind} ${fingerprint}`;
    const last = this.lastSent.get(key);
    if (last !== undefined && now - last < RESEND_AFTER_MS) return;
    this.lastSent.set(key, now);
    this.pending.push({ kind, summary, detail });
    if (this.pending.length > PENDING_LIMIT) this.pending.shift();
  }
}
