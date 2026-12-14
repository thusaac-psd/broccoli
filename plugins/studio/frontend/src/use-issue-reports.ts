import { useApiBasePath, useApiFetch } from '@broccoli/web-sdk/api';
import { withoutAddressFragment } from '@broccoli/web-sdk/screen';
import { useEffect, useRef } from 'react';

import type { ScreenFeed } from './feed/use-screen-feed.ts';
import { RELEASE } from './heartbeat.ts';
import { type Issue, IssueReports, type Sent } from './issue-reports.ts';

const NONE: readonly Issue[] = [];

/** How often what is due goes out. */
const TICK_MS = 3_000;
/** How long the feed must keep failing before it is a condition: one
    failed read the next one answers is not. */
const FEED_FAILING_MS = 10_000;

/** Which of the feed's reads fail now, as `board 503 · runs unreached`, or
    null while every read answers. Only statuses: a read's message could
    carry the key. */
export function feedFailure(feed: ScreenFeed): string | null {
  const failing = (['contest', 'show', 'board', 'runs', 'crib'] as const)
    .filter((name) => feed[name].failed !== null)
    .map((name) => {
      const status = feed[name].failed;
      return `${name} ${status ? status : 'unreached'}`;
    });
  return failing.length > 0 ? failing.join(' · ') : null;
}

/** `text` without the page's address fragment, where its key is. */
function clean(text: string): string {
  return withoutAddressFragment(text, window.location.hash);
}

/**
 * Tells Operations, with the screen's broadcast key, when the page crashes
 * or its feed keeps failing (`IssueReports`), and any condition of its own
 * while it is in `standing`. Without a key it reports nothing. It draws
 * nothing and swallows its own failures, so a report never shows on air.
 */
export function useIssueReports({
  contestId,
  key,
  source,
  feed,
  standing = NONE,
}: {
  contestId: number;
  key: string | null;
  source: string;
  feed: ScreenFeed;
  /** The page's own conditions that stand now. */
  standing?: readonly Issue[];
}) {
  const base = useApiBasePath();
  const apiFetch = useApiFetch();
  const failure = feedFailure(feed);
  const latest = useRef({ failure, source, standing });
  latest.current = { failure, source, standing };

  useEffect(() => {
    if (!key) return;
    const controller = new AbortController();
    const send = async (issue: Issue): Promise<Sent> => {
      const response = await apiFetch(
        `${base}/contests/${contestId}/broadcast/issues`,
        {
          method: 'POST',
          headers: {
            'Content-Type': 'application/json',
            'X-Broadcast-Key': key,
          },
          body: JSON.stringify({
            source: latest.current.source.slice(0, 64),
            condition: issue.condition,
            summary: issue.summary.slice(0, 300),
            detail: issue.detail?.slice(0, 4_000),
            release: RELEASE,
          }),
          signal: controller.signal,
        },
      );
      // Too many, or the server is down: later. Refused for good (a revoked
      // key, a malformed report): dropped, as sent.
      return response.status === 429 || response.status >= 500
        ? 'retry'
        : 'sent';
    };
    const reports = new IssueReports(send, () => performance.now());

    const crashed = (message: string, stack: string | undefined) => {
      try {
        reports.once({
          condition: 'crash',
          summary: clean(message) || 'Error',
          detail: stack ? clean(stack) : undefined,
        });
      } catch {
        // A report never breaks the page it reports on.
      }
    };
    const onError = (event: ErrorEvent) => {
      const error: unknown = event.error;
      crashed(event.message, error instanceof Error ? error.stack : undefined);
    };
    const onRejection = (event: PromiseRejectionEvent) => {
      const reason: unknown = event.reason;
      if (reason instanceof DOMException && reason.name === 'AbortError')
        return;
      crashed(
        reason instanceof Error ? reason.message : String(reason),
        reason instanceof Error ? reason.stack : undefined,
      );
    };
    window.addEventListener('error', onError);
    window.addEventListener('unhandledrejection', onRejection);

    let failingSince: number | null = null;
    let stood = new Set<string>();
    const timer = window.setInterval(() => {
      try {
        const { failure, standing } = latest.current;
        const standsNow = new Set<string>();
        for (const issue of standing) {
          standsNow.add(issue.condition);
          reports.raise(issue);
        }
        for (const condition of stood) {
          if (!standsNow.has(condition)) reports.clear(condition);
        }
        stood = standsNow;
        const now = performance.now();
        if (failure === null) {
          failingSince = null;
          reports.clear('feed');
        } else {
          failingSince ??= now;
          if (now - failingSince >= FEED_FAILING_MS)
            reports.raise({ condition: 'feed', summary: failure });
        }
        void reports.tick().catch(() => {});
      } catch {
        // As above: nothing of this reaches the page.
      }
    }, TICK_MS);

    return () => {
      controller.abort();
      window.clearInterval(timer);
      window.removeEventListener('error', onError);
      window.removeEventListener('unhandledrejection', onRejection);
    };
  }, [apiFetch, base, contestId, key]);
}
