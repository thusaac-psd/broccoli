import { onRequestOutcome, useApiClient } from '@broccoli/web-sdk/api';
import { useAuth } from '@broccoli/web-sdk/auth';
import { useEffect } from 'react';

import { appConfig } from '@/config';

import { clientIssues, takeOutdatedReload } from '../client-issue-store';
import { contestOfPage, describeRequest } from '../client-issues';

/** How often reports noted meanwhile are sent. */
const FLUSH_MS = 5_000;

function page(): string {
  return window.location.pathname;
}

/**
 * Feeds what the browser runs into to the tracker and sends what it reports,
 * while someone is signed in, so operators see it in the operations view.
 * Renders nothing.
 */
export function ClientIssueWatcher() {
  const { user } = useAuth();
  const apiClient = useApiClient();
  const signedIn = !!user;

  useEffect(() => {
    const unsubscribe = onRequestOutcome(({ method, url, status }) => {
      // Its own reports never report themselves.
      if (url.includes('/telemetry/')) return;
      clientIssues.requestSettled(
        describeRequest(method, url, appConfig.api.baseUrl),
        status,
        page(),
        performance.now(),
      );
    });
    const onOffline = () => clientIssues.browserOffline(performance.now());
    window.addEventListener('offline', onOffline);
    if (takeOutdatedReload()) clientIssues.outdated(page(), performance.now());
    return () => {
      unsubscribe();
      window.removeEventListener('offline', onOffline);
    };
  }, []);

  useEffect(() => {
    if (!signedIn) return;
    const flush = () => {
      for (const issue of clientIssues.takePending()) {
        void apiClient
          .POST('/telemetry/issues', {
            body: {
              kind: issue.kind,
              summary: issue.summary,
              contest_id: contestOfPage(issue.detail.page ?? page()) ?? null,
              detail: issue.detail,
            },
          })
          .catch(() => {
            // Telemetry never interrupts the contestant.
          });
      }
    };
    flush();
    const timer = window.setInterval(flush, FLUSH_MS);
    return () => window.clearInterval(timer);
  }, [signedIn, apiClient]);

  return null;
}
