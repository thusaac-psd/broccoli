import { expect, test } from '@playwright/test';

import { mockApi, NOW, runClockUntil } from './api';

const ANNOUNCEMENT = {
  id: 7,
  contest_id: 1,
  author_id: 1,
  author_name: 'admin',
  content: 'Problem B: the limit on n is 10^5, not 10^6.',
  clarification_type: 'announcement',
  recipient_id: null,
  recipient_name: null,
  is_public: true,
  replies: [],
  resolved: false,
  resolved_at: null,
  resolved_by: null,
  resolved_by_name: null,
  problem_id: null,
  claimed_by: null,
  claimed_by_name: null,
  claimed_at: null,
  created_at: new Date(NOW).toISOString(),
  updated_at: new Date(NOW).toISOString(),
};

// An announcement reaches every contestant on whatever page of the contest
// they are: a popup they must dismiss, and a badge on the Q&A link until
// they open it.
// On a phone the sidebar is a closed sheet, so the badge is on the button
// that opens it.
test('an announcement posted while a contestant is on a problem page pops up and is badged until Q&A is open', async ({
  page,
}) => {
  const badge = page.getByRole('status', { name: '1 new' });
  await page.clock.install({ time: NOW });
  await mockApi(page, 'contestant');
  let posted = false;
  await page.route(/\/api\/v1\/contests\/1\/clarifications(\?|$)/, (route) =>
    route.fulfill({
      headers: { date: new Date(NOW).toUTCString() },
      json: { data: posted ? [ANNOUNCEMENT] : [] },
    }),
  );
  await page.goto('/contests/1/problems/1');
  await expect(
    page.getByRole('heading', { name: 'Sum of Two Integers' }).first(),
  ).toBeVisible();
  await expect(badge).toBeHidden();

  posted = true;
  await runClockUntil(
    page,
    () =>
      expect(
        page.getByRole('dialog').getByText(ANNOUNCEMENT.content),
      ).toBeVisible({
        timeout: 500,
      }),
    { stepMs: 10_000, steps: 12 },
  );
  await expect(
    page.getByRole('dialog').getByText('New announcement'),
  ).toBeVisible();
  // The popup holds the page until it is dismissed; the badge stays after.
  await page.getByRole('button', { name: 'Got it' }).click();
  await expect(page.getByRole('dialog')).toBeHidden();
  await expect(badge).toBeVisible();

  await page.goto('/contests/1/qa');
  await expect(page.getByText(ANNOUNCEMENT.content).first()).toBeVisible();
  await expect(badge).toBeHidden();
});

// A runner on a contest page is mid-task: an announcement reaches them as a
// toast that fades, never the popup that holds the page.
test('an announcement reaches a runner as a toast, not a popup', async ({
  page,
}) => {
  await page.clock.install({ time: NOW });
  await mockApi(page, 'admin');
  await page.route('**/api/v1/auth/refresh', (route) =>
    route.fulfill({
      headers: { date: new Date(NOW).toUTCString() },
      json: {
        token: 'e2e',
        expires_in: 300,
        id: 3,
        username: 'runner',
        display_name: 'Runner',
        roles: ['runner'],
        permissions: ['contest:assist'],
      },
    }),
  );
  let posted = false;
  await page.route(/\/api\/v1\/contests\/1\/clarifications(\?|$)/, (route) =>
    route.fulfill({
      headers: { date: new Date(NOW).toUTCString() },
      json: { data: posted ? [ANNOUNCEMENT] : [] },
    }),
  );
  await page.goto('/contests/1');
  await expect(
    page.getByRole('heading', { name: 'Spring Training Contest 2026' }),
  ).toBeVisible();

  posted = true;
  await runClockUntil(
    page,
    () =>
      expect(page.getByText(ANNOUNCEMENT.content)).toBeVisible({
        timeout: 500,
      }),
    // Short steps: the toast fades on this clock too.
    { stepMs: 1_000, steps: 120 },
  );
  await expect(page.getByRole('dialog')).toHaveCount(0);
});
