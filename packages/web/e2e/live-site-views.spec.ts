import type { Page } from '@playwright/test';

import { cursorPage, submission } from './api';
import plugin from './fixture-plugin.json' with { type: 'json' };
import registries from './fixture-registries.json' with { type: 'json' };
import { type LiveView, liveViewChecks } from './live';

// The site's views (operations, administration, the languages a problem
// takes) prove both halves of `useLiveQuery` on the tab's site channel: they
// read again when the stream tells them their topic changed (and not before),
// and they still poll at their own pace once the stream is down.

const VIEWS: LiveView[] = [
  {
    name: "the dead letter queue's figures",
    viewer: 'admin',
    path: '/admin/dlq',
    reads: /^\/dlq\/stats$/,
    change: { topic: 'dlq' },
    pollsWithinMs: 15_000,
  },
  {
    name: "the dead letter queue's list",
    viewer: 'admin',
    path: '/admin/dlq',
    reads: /^\/dlq$/,
    change: { topic: 'dlq' },
    pollsWithinMs: 15_000,
  },
  {
    name: "contestants' reported issues",
    viewer: 'admin',
    path: '/admin/system?tab=issues',
    reads: /^\/admin\/system\/client-issues$/,
    change: { topic: 'ops.issues' },
    pollsWithinMs: 15_000,
  },
  {
    name: 'the system errors',
    viewer: 'admin',
    path: '/admin/system?tab=errors',
    reads: /^\/admin\/system\/system-errors$/,
    change: { topic: 'submissions' },
    pollsWithinMs: 15_000,
  },
  {
    name: 'every submission',
    viewer: 'admin',
    path: '/admin/submissions',
    reads: /^\/submissions$/,
    change: { topic: 'submissions' },
    pollsWithinMs: 15_000,
    // A row still being judged keeps the list polling; a settled list
    // reads only when told.
    pending: async (page) => {
      await page.route(/\/api\/v1\/submissions(\?|$)/, (route) =>
        route.fulfill({
          json: cursorPage([
            {
              ...submission(3, 2, 'Accepted'),
              status: 'Running',
              verdict: null,
            },
          ]),
        }),
      );
    },
  },
  {
    name: 'the plugins',
    viewer: 'admin',
    path: '/admin/plugins',
    reads: /^\/admin\/plugins$/,
    change: { topic: 'plugins' },
    pollsWithinMs: 8_000,
    // A plugin some server has yet to apply keeps the page polling.
    pending: (page) => servePlugins(page, 'pending'),
  },
  {
    name: 'the languages a problem takes',
    viewer: 'contestant',
    path: '/contests/1/problems/1',
    reads: /^\/plugins\/registries$/,
    change: { topic: 'registries' },
    pollsWithinMs: 40_000,
    // No language open: asked for again at the outage pace.
    pending: async (page) => {
      await page.route('**/api/v1/plugins/registries', (route) =>
        route.fulfill({ json: { ...registries, languages: [] } }),
      );
    },
  },
];

async function servePlugins(page: Page, state: string) {
  await page.route(/\/api\/v1\/admin\/plugins$/, (route) =>
    route.fulfill({
      json: [{ ...plugin, fleet: { ...plugin.fleet, state } }],
    }),
  );
}

liveViewChecks(VIEWS);
