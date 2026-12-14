import { expect, test } from '@playwright/test';

import { mockApi, NOW } from './api';

const at = (minutesAgo: number) =>
  new Date(NOW - minutesAgo * 60_000).toISOString();

function clarification(
  id: number,
  type: 'announcement' | 'question',
  content: string,
  minutesAgo: number,
  extra: Record<string, unknown> = {},
) {
  return {
    id,
    contest_id: 1,
    author_id: type === 'announcement' ? 1 : 2,
    author_name: type === 'announcement' ? 'admin' : 'alice',
    content,
    clarification_type: type,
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
    pinned_at: null,
    created_at: at(minutesAgo),
    updated_at: at(minutesAgo),
    ...extra,
  };
}

const FAQ = clarification(
  1,
  'announcement',
  'FAQ: the judges answer in English or Chinese.',
  120,
  { pinned_at: at(5) },
);
const NEWER = clarification(
  2,
  'announcement',
  'Problem B: the limit on n is 10^5.',
  10,
);
const QUESTION = clarification(3, 'question', 'Is the input sorted?', 1);

// A pinned announcement stays on top of a contestant's Q&A, however much
// was asked or announced after it.
test('a pinned announcement leads the contestant Q&A', async ({ page }) => {
  await mockApi(page, 'contestant');
  await page.route(/\/api\/v1\/contests\/1\/clarifications(\?|$)/, (route) =>
    route.fulfill({ json: { data: [QUESTION, NEWER, FAQ] } }),
  );
  await page.goto('/contests/1/qa');
  const rows = page
    .getByRole('region', { name: 'Questions' })
    .getByRole('listitem');
  await expect(rows.first()).toContainText(FAQ.content);
  await expect(rows.first()).toContainText('Pinned');
  await expect(rows.nth(1)).not.toContainText('Pinned');
});

// A pinned announcement for the contest in general leads every problem's
// clarifications panel too.
test('a pinned announcement leads the problem page panel', async ({ page }) => {
  await mockApi(page, 'contestant');
  await page.route(/\/api\/v1\/contests\/1\/clarifications(\?|$)/, (route) =>
    route.fulfill({
      json: { data: [{ ...NEWER, problem_id: 1 }, FAQ] },
    }),
  );
  await page.goto('/contests/1/problems/1');
  const panel = page.getByTestId('problem-clarifications');
  await expect(panel.getByText('2 clarifications')).toBeVisible();
  await panel.getByRole('button', { name: /2 clarifications/ }).click();
  await expect(panel.getByRole('listitem').first()).toContainText(FAQ.content);
});

// A judge pins an announcement from the desk, and unpins a pinned one.
test('a judge pins and unpins an announcement on the desk', async ({
  page,
}) => {
  await mockApi(page, 'admin');
  let pinnedAt: string | null = null;
  const sent: unknown[] = [];
  await page.route(/\/api\/v1\/contests\/1\/clarifications(\?|$)/, (route) =>
    route.fulfill({
      json: { data: [{ ...NEWER, pinned_at: pinnedAt }] },
    }),
  );
  await page.route(
    /\/api\/v1\/contests\/1\/clarifications\/2\/pin$/,
    (route) => {
      const body = route.request().postDataJSON() as { pinned: boolean };
      sent.push(body);
      pinnedAt = body.pinned ? at(0) : null;
      return route.fulfill({ json: { ...NEWER, pinned_at: pinnedAt } });
    },
  );
  await page.goto('/contests/1/qa?view=announcements&id=2');
  const thread = page.getByRole('region', { name: 'Selected question' });
  await thread.getByRole('button', { name: 'Pin', exact: true }).click();
  await expect(thread.getByText('Pinned', { exact: true })).toBeVisible();
  await thread.getByRole('button', { name: 'Unpin' }).click();
  await expect(thread.getByText('Pinned', { exact: true })).toBeHidden();
  expect(sent).toEqual([{ pinned: true }, { pinned: false }]);
});
