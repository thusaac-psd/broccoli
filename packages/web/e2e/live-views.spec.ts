import { expect, type Page, test } from '@playwright/test';

import { cursorPage, opened, REPORT, runClockSettled, submission } from './api';
import {
  type LiveView,
  liveViewChecks,
  openLiveView,
  sendLiveChange,
  settleLive,
} from './live';

// Every view that reads changing data proves both halves of `useLiveQuery`:
// it reads again when the stream tells it its topic changed (and not before),
// and it still polls at its own pace once the stream is down.

/** A row still being judged, which keeps a list polling. */
const judging = {
  ...submission(3, 2, 'Accepted'),
  status: 'Running',
  verdict: null,
};

const VIEWS: LiveView[] = [
  {
    name: 'the contest',
    viewer: 'contestant',
    path: '/contests/1',
    reads: /^\/contests\/1$/,
    change: { topic: 'contest', contest: 1 },
    // A running contest's poll, at most 1.25 times RUNNING_CONTEST_POLL_MS.
    pollsWithinMs: 80_000,
  },
  {
    name: "the contest's problem list",
    viewer: 'contestant',
    path: '/contests/1/problems/1',
    reads: /^\/contests\/1\/problems$/,
    change: { topic: 'contest', contest: 1 },
    pollsWithinMs: 70_000,
  },
  {
    name: "the contest's questions",
    viewer: 'contestant',
    path: '/contests/1/QA',
    reads: /^\/contests\/1\/clarifications$/,
    change: { topic: 'clarifications', contest: 1 },
    // PUBLIC_THREADS_TURNOVER_MS: it waits out the server's shared copy.
    delayMs: 2_500,
    pollsWithinMs: 10_000,
  },
  {
    name: "a contestant's contest submissions",
    viewer: 'contestant',
    path: '/contests/1/submissions',
    reads: /^\/contests\/1\/submissions$/,
    change: { topic: 'submission', contest: 1, subject: 3 },
    pollsWithinMs: 15_000,
    pending: servePendingList,
  },
  {
    name: "a contestant's progress on a contest's problems",
    viewer: 'contestant',
    path: '/contests/1',
    reads: /^\/contests\/1\/submissions\/progress$/,
    change: { topic: 'submission', contest: 1, subject: 3 },
    pollsWithinMs: 15_000,
    pending: async (page) => {
      await page.route('**/api/v1/contests/1/submissions/progress', (route) =>
        route.fulfill({ json: [{ problem_id: 1, progress: 'judging' }] }),
      );
    },
  },
  {
    name: "how many solved each of a contest's problems",
    viewer: 'admin',
    path: '/contests/1',
    reads: /^\/contests\/1\/report$/,
    change: { topic: 'submissions', contest: 1 },
    // It reads the report twice a minute at most.
    delayMs: 30_000,
    pollsWithinMs: 40_000,
    pending: async (page) => {
      await page.route('**/api/v1/contests/1/report', (route) =>
        route.fulfill({ json: { ...REPORT, phase: 'running', problems: [] } }),
      );
    },
  },
  {
    name: "a judge's contest submissions",
    viewer: 'admin',
    path: '/contests/1/submissions',
    reads: /^\/contests\/1\/submissions$/,
    change: { topic: 'submissions', contest: 1 },
    pollsWithinMs: 15_000,
    pending: servePendingList,
  },
  {
    name: "a problem's own recent submissions",
    viewer: 'contestant',
    path: '/contests/1/problems/1',
    reads: /^\/contests\/1\/submissions$/,
    change: { topic: 'submission', contest: 1, subject: 3 },
    pollsWithinMs: 15_000,
    pending: servePendingList,
  },
  {
    name: "a practice problem's own recent submissions",
    viewer: 'contestant',
    path: '/problems/1',
    reads: /^\/submissions$/,
    change: { topic: 'submission', subject: 3 },
    pollsWithinMs: 15_000,
    pending: async (page) => {
      await page.route(/\/api\/v1\/submissions(\?|$)/, (route) =>
        route.fulfill({ json: cursorPage([judging]) }),
      );
    },
  },
  {
    name: 'a submission',
    viewer: 'contestant',
    path: '/submissions/1',
    reads: /^\/submissions\/1$/,
    change: { topic: 'submission', contest: 1, subject: 1 },
    pollsWithinMs: 10_000,
    pending: async (page) => {
      await page.route('**/api/v1/submissions/1', (route) =>
        route.fulfill({
          json: {
            ...opened(submission(1, 2, 'Accepted')),
            status: 'Running',
            files: [{ filename: 'main.cpp', content: 'int main() {}\n' }],
            result: null,
          },
        }),
      );
    },
  },
  {
    name: "the contest's public ranking",
    viewer: 'contestant',
    path: '/public/contests/1/ranking',
    reads: /^\/contests\/1\/spectate$/,
    change: { topic: 'contest', contest: 1 },
    pollsWithinMs: 80_000,
  },
];

async function servePendingList(page: Page) {
  await page.route(/\/api\/v1\/contests\/1\/submissions(\?|$)/, (route) =>
    route.fulfill({ json: cursorPage([judging]) }),
  );
}

liveViewChecks(VIEWS);

test('a submission reads nothing when another submission of its viewer is judged', async ({
  page,
}) => {
  const view = VIEWS.find((v) => v.path === '/submissions/1')!;
  const reads = await openLiveView(page, view, false);
  await settleLive(page);
  const before = reads();
  await sendLiveChange(page, { topic: 'submission', contest: 1, subject: 2 });
  await runClockSettled(page, 5_000, 1_000);
  expect(reads()).toBe(before);
});
