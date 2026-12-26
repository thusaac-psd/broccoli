import {
  cursorPage,
  expect,
  mockApi,
  openFilters,
  submission,
  test,
} from './api';

// An admin narrows every submission down by the contest, problem and user
// they know by name, and a bulk rejudge says how many it takes before it
// queues them.
test('all submissions filter by contest, problem and user by name, and a bulk rejudge asks first', async ({
  page,
}) => {
  await mockApi(page, 'admin');
  const listed: URL[] = [];
  await page.route(/\/api\/v1\/contests\/1\/submissions\?/, (route) => {
    listed.push(new URL(route.request().url()));
    return route.fulfill({
      json: cursorPage([submission(2, 2, 'WrongAnswer')]),
    });
  });
  const rejudged: unknown[] = [];
  await page.route(/\/api\/v1\/submissions\/bulk-rejudge$/, (route) => {
    rejudged.push(route.request().postDataJSON());
    return route.fulfill({ json: { queued: 1 } });
  });

  await page.goto('/admin/submissions');
  await openFilters(page);
  await page.getByRole('button', { name: 'Contest' }).click();
  await page
    .getByRole('combobox', { name: 'Search contests by title or ID' })
    .fill('spring');
  await page
    .getByRole('option', { name: /Spring Training Contest 2026/ })
    .click();
  await page.getByRole('button', { name: 'Problem' }).click();
  await page
    .getByRole('combobox', { name: 'Search by label, title or ID' })
    .fill('c');
  await page.getByRole('option', { name: /Matrix/ }).click();
  await page.getByRole('button', { name: 'User' }).click();
  await page
    .getByRole('combobox', { name: 'Search by username, name or ID' })
    .fill('ali');
  await page.getByRole('option', { name: /alice/ }).click();

  await expect(page).toHaveURL(/contest=1/);
  await expect(page).toHaveURL(/problem=3/);
  await expect(page).toHaveURL(/user=2/);
  await expect.poll(() => listed.at(-1)?.searchParams.get('user_id')).toBe('2');
  expect(listed.at(-1)?.searchParams.get('problem_id')).toBe('3');
  await expect(
    page.getByRole('button', { name: 'Problem: Matrix' }),
  ).toBeVisible();

  await page
    .getByRole('checkbox', { name: 'Toggle selection for submission #2' })
    .click();
  await page
    .getByRole('region', { name: 'Selection' })
    .getByRole('button', { name: 'Rejudge', exact: true })
    .click();
  const dialog = page.getByRole('dialog');
  await expect(dialog).toContainText('Rejudge 1 submission?');
  await expect(dialog).toContainText('replaces the current one');
  expect(rejudged).toEqual([]);
  await dialog.getByRole('button', { name: 'Rejudge 1 submission' }).click();
  await expect(
    page.getByText('Queued 1 submission for rejudge.'),
  ).toBeVisible();
  expect(rejudged).toEqual([{ submission_ids: [2], apply_immediately: true }]);

  await page.getByRole('button', { name: 'Clear filters' }).click();
  await expect(page).not.toHaveURL(/contest=|problem=|user=/);
});

// A contest has thousands of submissions, so the matching ones are read only
// when they are all asked for, never while the list is just looked at.
test('selecting every match reads them only when asked', async ({ page }) => {
  await mockApi(page, 'admin');
  const reads: URL[] = [];
  await page.route(/\/api\/v1\/contests\/1\/submissions\?/, (route) => {
    const url = new URL(route.request().url());
    reads.push(url);
    const next = url.searchParams.get('cursor') === 'next';
    return route.fulfill({
      json: {
        data: [submission(next ? 3 : 2, 2, 'WrongAnswer')],
        pagination: {
          ...cursorPage([]).pagination,
          has_more: !next,
          next_cursor: next ? null : 'next',
          total: 2,
        },
      },
    });
  });
  const rejudged: unknown[] = [];
  await page.route(/\/api\/v1\/submissions\/bulk-rejudge$/, (route) => {
    rejudged.push(route.request().postDataJSON());
    return route.fulfill({ json: { queued: 2 } });
  });
  await page.goto('/contests/1/submissions');
  await page
    .getByRole('checkbox', { name: 'Toggle selection for submission #2' })
    .click();
  const bar = page.getByRole('region', { name: 'Selection' });
  await expect(
    bar.getByRole('button', { name: 'Select all 2 matches' }),
  ).toBeVisible();
  expect(reads.some((url) => url.searchParams.has('cursor'))).toBe(false);
  await bar.getByRole('button', { name: 'Select all 2 matches' }).click();
  await bar.getByRole('button', { name: 'Rejudge', exact: true }).click();
  await page
    .getByRole('dialog')
    .getByRole('button', { name: 'Rejudge 2 submissions' })
    .click();
  await expect.poll(() => rejudged).toHaveLength(1);
  expect(rejudged[0]).toMatchObject({ submission_ids: [2, 3] });
});
