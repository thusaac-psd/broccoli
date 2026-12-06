import { onRequestOutcome, useApiClient } from '@broccoli/web-sdk/api';
import { useAuth } from '@broccoli/web-sdk/auth';
import { useEffect } from 'react';
import { useLocation } from 'react-router';

import { appConfig } from '@/config';

import { describeClick } from '../click-steps';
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
 * Also notes the steps a report attaches: the pages opened and the controls
 * clicked (`describeClick`, which never reads what was typed). Renders
 * nothing.
 */
export function ClientIssueWatcher() {
  const { user } = useAuth();
  const apiClient = useApiClient();
  const userId = user?.id;
  const { pathname } = useLocation();

  useEffect(() => {
    clientIssues.navigated(pathname, performance.now());
  }, [pathname]);

  useEffect(() => {
    const note = (target: EventTarget | null) => {
      const step = describeClick(target);
      if (step) clientIssues.clicked(step, performance.now());
    };
    // A press is noted as it starts: a menu that opens on it covers the
    // page before the click lands. A click with no press behind it
    // (`detail` 0) is a key working a control.
    const onPointerDown = (e: PointerEvent) => note(e.target);
    const onClick = (e: MouseEvent) => {
      if (e.detail === 0) note(e.target);
    };
    const options = { capture: true, passive: true };
    document.addEventListener('pointerdown', onPointerDown, options);
    document.addEventListener('click', onClick, options);
    return () => {
      document.removeEventListener('pointerdown', onPointerDown, options);
      document.removeEventListener('click', onClick, options);
    };
  }, []);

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
    if (userId === undefined) return;
    const flush = () => {
      for (const issue of clientIssues.takePending()) {
        apiClient
          .POST('/telemetry/issues', {
            body: {
              kind: issue.kind,
              summary: issue.summary,
              contest_id: contestOfPage(issue.detail.page ?? page()) ?? null,
              detail: issue.detail,
            },
          })
          .then(
            ({ response }) => {
              // Sent again on the next flush while the server fails; a
              // refusal (a quota, a bad body) is not retried.
              if (response.status >= 500) clientIssues.giveBack([issue]);
            },
            // The server never answered: telemetry never interrupts the
            // contestant, and the issue waits for the next flush.
            () => clientIssues.giveBack([issue]),
          );
      }
    };
    flush();
    const timer = window.setInterval(flush, FLUSH_MS);
    return () => {
      window.clearInterval(timer);
      // What this user's browser noted is never sent as the next user's.
      clientIssues.takePending();
      clientIssues.forgetSteps();
    };
  }, [userId, apiClient]);

  return null;
}
