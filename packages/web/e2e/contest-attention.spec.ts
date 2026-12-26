import { expect, type Page, test } from '@playwright/test';

import { contest, mockApi, NOW, REPORT } from './api';

// What waits on a contest's staff, on its overview: a line for each thing to
// do, and one sentence once there is none.

const question = (id: number, minutesAgo: number) => ({
  id,
  contest_id: 1,
  author_id: 2,
  author_name: 'alice',
  content: 'Is the graph connected?',
  clarification_type: 'question',
  recipient_id: null,
  recipient_name: null,
  is_public: false,
  resolved: false,
  problem_id: null,
  created_at: new Date(NOW - minutesAgo * 60_000).toISOString(),
  updated_at: new Date(NOW - minutesAgo * 60_000).toISOString(),
  replies: [],
});

const list = (page: Page) =>
  page
    .locator('section')
    .filter({ has: page.getByRole('heading', { name: 'Needs attention' }) });

test('staff see each thing that waits, and it opens where it is handled', async ({
  page,
}) => {
  await mockApi(page, 'admin');
  await page.route('**/api/v1/contests/1/clarifications', (route) =>
    route.fulfill({ json: { data: [question(1, 3), question(2, 17)] } }),
  );
  await page.goto('/contests/1');

  const lines = list(page).getByRole('listitem');
  await expect(lines).toHaveText([
    '2 questions waiting for an answerlongest wait 17 min',
    '2 of 40 contestants not signed in',
  ]);
  await expect(lines.nth(0).getByRole('link')).toHaveAttribute(
    'href',
    '/contests/1/qa',
  );

  await lines.nth(1).getByRole('button').click();
  const absent = page.getByRole('dialog', { name: 'Not signed in' });
  await expect(absent.getByRole('row')).toHaveText([
    'RoomSeatContestant',
    'Lab 1A7Binary Beansteam21',
    'Lab 2C3team34',
  ]);
});

test('with nothing to do the list says so', async ({ page }) => {
  await mockApi(page, 'admin');
  await page.route('**/api/v1/contests/1/attendance', (route) =>
    route.fulfill({
      json: { since: '', participants: 40, absent_count: 0, absent: [] },
    }),
  );
  await page.goto('/contests/1');
  await expect(list(page).getByText('Nothing is waiting.')).toBeVisible();
  await expect(list(page).getByRole('listitem')).toHaveCount(0);
});

test('an attendance that cannot be read is not shown as nothing to do', async ({
  page,
}) => {
  await mockApi(page, 'admin');
  await page.route('**/api/v1/contests/1/attendance', (route) =>
    route.fulfill({
      status: 400,
      json: { code: 'VALIDATION_ERROR', message: 'no' },
    }),
  );
  await page.goto('/contests/1');
  await expect(
    list(page).getByText("Couldn't check who has signed in."),
  ).toBeVisible();
  await expect(list(page).getByText('Nothing is waiting.')).toBeHidden();
});

test('a contestant sees neither the list nor how others do', async ({
  page,
}) => {
  await mockApi(page, 'contestant');
  await page.goto('/contests/1');
  const table = page.getByRole('main').getByRole('table');
  await expect(table.getByRole('row').nth(1)).toBeVisible();
  await expect(list(page)).toHaveCount(0);
  await expect(table.getByText('Tried', { exact: true })).toHaveCount(1);
  await expect(table.getByRole('columnheader', { name: 'Solved' })).toHaveCount(
    0,
  );
});

test('a problem many tried and nobody solved is pointed out', async ({
  page,
}) => {
  await mockApi(page, 'admin');
  const numbers = (problem_id: number, tried: number, solved: number) => ({
    problem_id,
    label: 'ABC'[problem_id - 1],
    title: '',
    submissions: tried,
    attempted_users: tried,
    solved_users: solved,
    first_solve_ms: null,
    outcomes: [],
  });
  await page.route('**/api/v1/contests/1/report', (route) =>
    route.fulfill({
      json: {
        ...REPORT,
        phase: 'running',
        problems: [numbers(1, 30, 21), numbers(2, 5, 0), numbers(3, 4, 0)],
      },
    }),
  );
  await page.goto('/contests/1');
  const table = page.getByRole('main').getByRole('table');
  const cells = (row: number) =>
    table.getByRole('row').nth(row).getByRole('cell');
  await expect(cells(1).nth(2)).toHaveText('30');
  await expect(cells(1).nth(3)).toHaveText('21');
  await expect(cells(2).nth(3)).toHaveAttribute('title', /nobody has solved/);
  await expect(cells(3).nth(3)).not.toHaveAttribute('title');
});

test('a contest that is over is no longer checked for being ready to run', async ({
  page,
}) => {
  await mockApi(page, 'admin');
  let over = false;
  await page.route('**/api/v1/contests/1', (route) =>
    route.fulfill({
      json: over
        ? contest(1, 'Weekly Round', -360, -60, 'ended')
        : contest(1, 'Weekly Round', 60, 360, 'upcoming'),
    }),
  );
  await page.route('**/api/v1/contests/1/readiness', (route) =>
    route.fulfill({
      json: {
        contest_id: 1,
        ready: false,
        issues: [],
        config_issues: [],
        problems: [],
      },
    }),
  );
  await page.goto('/contests/1');
  const actions = page.getByRole('heading', { name: 'Actions' }).locator('..');
  const notReady = actions.getByRole('button', { name: 'Not ready' });
  await expect(notReady).toBeVisible();

  over = true;
  await page.reload();
  await expect(
    actions.getByRole('button', { name: 'Contest settings' }),
  ).toBeVisible();
  await expect(notReady).toHaveCount(0);
});
