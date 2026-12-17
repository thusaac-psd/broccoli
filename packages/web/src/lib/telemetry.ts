import {
  withoutAddressFragment,
  withoutFragment,
} from '@broccoli/web-sdk/screen';

import { appConfig } from '@/config';
import { clientIssues } from '@/features/ops/client-issue-store';

import { ErrorBeacons, errorKey } from './error-beacons';

const TELEMETRY_BASE = `${appConfig.api.baseUrl}/telemetry`;

const errorBeacons = new ErrorBeacons();

/**
 * Logs an error on the server. A crash is also raised to operators; a
 * `minor` error (`classifyWindowError`, `classifyRejection`) is only kept
 * as a step of what led up to a user's own report.
 */
export function reportError(
  error: {
    message: string;
    stack?: string;
    url?: string;
    requestId?: string;
  },
  severity: 'crash' | 'minor' = 'crash',
) {
  if (severity === 'crash') {
    // Signed in, operators see it too, with who it hit (`ClientIssueWatcher`).
    clientIssues.crashed(
      error.message,
      error.stack,
      window.location.pathname,
      performance.now(),
    );
  } else {
    clientIssues.erredMinor(error.message, performance.now());
  }
  // A loop's repeats are counted, not each sent (`error-beacons.ts`).
  const repeats = errorBeacons.take(
    errorKey(error.message, error.url),
    performance.now(),
  );
  if (repeats === null) return;
  // Nothing of the address's fragment leaves the page: a screen's key is
  // there (`@broccoli/web-sdk/screen`).
  const fragment = window.location.hash;
  const body = JSON.stringify({
    message: withoutAddressFragment(error.message, fragment),
    stack:
      error.stack === undefined
        ? undefined
        : withoutAddressFragment(error.stack, fragment),
    url: withoutAddressFragment(
      withoutFragment(error.url ?? window.location.href),
      fragment,
    ),
    request_id: error.requestId,
    repeats,
  });

  if (navigator.sendBeacon) {
    navigator.sendBeacon(
      `${TELEMETRY_BASE}/errors`,
      new Blob([body], { type: 'application/json' }),
    );
  } else {
    fetch(`${TELEMETRY_BASE}/errors`, {
      method: 'POST',
      body,
      headers: { 'Content-Type': 'application/json' },
      keepalive: true,
    }).catch(() => {});
  }
}

export function reportVitals() {
  import('web-vitals').then(({ onCLS, onINP, onLCP, onFCP, onTTFB }) => {
    const vitals: Array<{ name: string; value: number; url?: string }> = [];

    const flush = () => {
      if (vitals.length === 0) return;
      const body = JSON.stringify({ vitals: [...vitals] });
      vitals.length = 0;

      if (navigator.sendBeacon) {
        navigator.sendBeacon(
          `${TELEMETRY_BASE}/vitals`,
          new Blob([body], { type: 'application/json' }),
        );
      } else {
        fetch(`${TELEMETRY_BASE}/vitals`, {
          method: 'POST',
          body,
          headers: { 'Content-Type': 'application/json' },
          keepalive: true,
        }).catch(() => {});
      }
    };

    const collect = (metric: { name: string; value: number }) => {
      vitals.push({
        name: metric.name,
        value: metric.value,
        url: withoutFragment(window.location.href),
      });
    };

    onCLS(collect);
    onINP(collect);
    onLCP(collect);
    onFCP(collect);
    onTTFB(collect);

    document.addEventListener('visibilitychange', () => {
      if (document.visibilityState === 'hidden') flush();
    });
  });
}
