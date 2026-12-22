import { expect, type Page, test } from '@playwright/test';

import { mockApi } from './api';

// Where a contestant stands on each problem, beside it on the contest's
// overview and in the sidebar.

const progress = (page: Page, entries: unknown[]) =>
  page.route('**/api/v1/contests/1/submissions/progress', (route) =>
    route.fulfill({ json: entries }),
  );

test('each problem shows where the contestant stands on it', async ({
  page,
}) => {
  await mockApi(page, 'contestant');
  await progress(page, [
    { problem_id: 1, progress: 'solved' },
    { problem_id: 2, progress: 'withheld' },
  ]);
  await page.goto('/contests/1');

  const rows = page.getByRole('main').getByRole('table').getByRole('row');
  await expect(rows.nth(0)).toContainText('Your progress');
  await expect(rows.nth(1)).toContainText('Solved');
  await expect(rows.nth(2)).toContainText('Result hidden');
  await expect(rows.nth(3).getByRole('cell').nth(2)).toBeEmpty();
});

test('the overview has no progress column before the first submission', async ({
  page,
}) => {
  await mockApi(page, 'contestant');
  await progress(page, []);
  const read = page.waitForResponse(/\/contests\/1\/submissions\/progress$/);
  await page.goto('/contests/1');
  await read;

  const table = page.getByRole('main').getByRole('table');
  await expect(table.getByRole('row').nth(1)).toBeVisible();
  await expect(table.getByRole('columnheader')).toHaveText([
    'Label',
    'Title',
    '',
  ]);
});

test('the sidebar names the progress in the link to a problem', async ({
  page,
}, info) => {
  test.skip(info.project.name !== 'desktop', 'The sidebar is a drawer.');
  await mockApi(page, 'contestant');
  await progress(page, [{ problem_id: 1, progress: 'judging' }]);
  await page.goto('/contests/1/problems/2');

  const link = (id: number) =>
    page.locator(`[data-sidebar="menu"] a[href="/contests/1/problems/${id}"]`);
  await expect(link(1)).toHaveAccessibleName(/Judging$/);
  await expect(link(2)).not.toHaveAccessibleName(/Judging|Solved|Tried/);
});
