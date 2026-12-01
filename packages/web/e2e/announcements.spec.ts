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
  created_at: new Date(NOW).toISOString(),
  updated_at: new Date(NOW).toISOString(),
};

// An announcement reaches every contestant on whatever page of the contest
// they are: a toast once, and a badge on the Q&A link until they open it.
// On a phone the sidebar is a closed sheet, so the badge is on the button
// that opens it.
test('an announcement posted while a contestant is on a problem page is toasted and badged until Q&A is open', async ({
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
      expect(page.getByText(ANNOUNCEMENT.content)).toBeVisible({
        timeout: 500,
      }),
    { stepMs: 10_000, steps: 12 },
  );
  await expect(page.getByText('New announcement')).toBeVisible();
  await expect(badge).toBeVisible();

  await page.getByRole('button', { name: 'Open Q & A' }).click();
  await expect(page).toHaveURL(/\/contests\/1\/qa$/i);
  await expect(badge).toBeHidden();
});
