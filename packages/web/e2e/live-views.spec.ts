import { expect, type Page, test } from '@playwright/test';

import {
  cursorPage,
  mockApi,
  NOW,
  runClockSettled,
  submission,
  type Viewer,
} from './api';
import {
  countReads,
  expectPollsWhileDown,
  expectReadOnChange,
  type LiveChange,
  sendLiveChange,
  serveLiveStream,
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

interface LiveView {
  name: string;
  viewer: Viewer;
  path: string;
  /** The API path the view reads, without `/api/v1`. */
  reads: RegExp;
  change: LiveChange;
  /** How long its own poll may take while the stream is down. */
  pollsWithinMs: number;
  /** Serves what keeps the view polling, after the mock. */
  pending?: (page: Page) => Promise<void>;
}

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
            ...submission(1, 2, 'Accepted'),
            status: 'Running',
            verdict: null,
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

async function open(page: Page, view: LiveView, pending: boolean) {
  await page.clock.install({ time: NOW });
  await serveLiveStream(page);
  await mockApi(page, view.viewer);
  if (pending) await view.pending?.(page);
  const reads = countReads(page, view.reads);
  await page.goto(view.path);
  return reads;
}

for (const view of VIEWS) {
  test(`${view.name} reads again when the stream tells of a change`, async ({
    page,
  }) => {
    const reads = await open(page, view, false);
    await expectReadOnChange(page, reads, view.change);
  });

  test(`${view.name} still polls once the stream is down`, async ({ page }) => {
    const reads = await open(page, view, true);
    await expectPollsWhileDown(page, reads, view.pollsWithinMs);
  });
}

test('a submission reads nothing when another submission of its viewer is judged', async ({
  page,
}) => {
  const view = VIEWS.find((v) => v.path === '/submissions/1')!;
  const reads = await open(page, view, false);
  await settleLive(page);
  const before = reads();
  await sendLiveChange(page, { topic: 'submission', contest: 1, subject: 2 });
  await runClockSettled(page, 5_000, 1_000);
  expect(reads()).toBe(before);
});
