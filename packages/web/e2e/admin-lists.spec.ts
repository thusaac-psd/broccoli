import { expect, mockApi, numberedPage, problem, test } from './api';

// The problem library narrows by visibility and acts on the problems picked:
// a bulk delete says how many it takes before it runs, and names each
// problem it kept with why.
test('the problem library filters by visibility and deletes or adds picked problems together', async ({
  page,
}) => {
  await mockApi(page, 'admin');
  const listed: URL[] = [];
  await page.route(/\/api\/v1\/problems\?/, (route) => {
    listed.push(new URL(route.request().url()));
    return route.fulfill({ json: numberedPage([3, 2, 1].map(problem)) });
  });
  const deleted: unknown[] = [];
  await page.route(/\/api\/v1\/problems\/bulk$/, (route) => {
    deleted.push(route.request().postDataJSON());
    return route.fulfill({
      json: {
        done: [3],
        refused: [{ id: 2, code: 'CONFLICT', message: 'part of a contest' }],
      },
    });
  });
  const added: unknown[] = [];
  await page.route(/\/api\/v1\/contests\/1\/problems\/bulk$/, (route) => {
    added.push(route.request().postDataJSON());
    return route.fulfill({ json: { done: [1], refused: [] } });
  });

  await page.goto('/problems');
  await page.getByRole('button', { name: 'Any visibility' }).click();
  await page.getByRole('menuitem', { name: 'Hidden' }).click();
  await expect(page).toHaveURL(/visibility=hidden/);
  await expect
    .poll(() => listed.at(-1)?.searchParams.get('is_public'))
    .toBe('false');

  await page.getByLabel('Select Matrix').check();
  await page
    .getByLabel('Select Shortest Path on a Very Long Named Grid Problem')
    .check();
  const bar = page.getByRole('region', { name: 'Selection' });
  await expect(bar).toContainText('2 selected');
  await bar.getByRole('button', { name: 'Delete' }).click();
  const dialog = page.getByRole('dialog');
  await expect(dialog).toContainText('Delete 2 problems?');
  expect(deleted).toEqual([]);
  await dialog.getByRole('button', { name: 'Delete 2 problems' }).click();
  await expect(page.getByText('Deleted 1 problem.')).toBeVisible();
  await expect(
    page.getByText(
      'Kept 1: Shortest Path on a Very Long Named Grid Problem (part of a contest)',
    ),
  ).toBeVisible();
  expect(deleted).toEqual([{ problem_ids: [3, 2] }]);
  // The problem it kept stays picked, so it can be acted on again.
  await expect(bar).toContainText('1 selected');

  await bar.getByRole('button', { name: 'Clear selection' }).click();
  await page.getByLabel('Select Sum of Two Integers').check();
  await page.getByRole('button', { name: 'Add to contest' }).click();
  const add = page.getByRole('dialog');
  await expect(add).toContainText('Add 1 problem to a contest');
  await add.getByRole('button', { name: 'Contest' }).click();
  await page
    .getByRole('combobox', { name: 'Search contests by title or ID' })
    .fill('1');
  await page
    .getByRole('option', { name: /Spring Training Contest 2026/ })
    .click();
  await add.getByRole('button', { name: 'Add 1 problem' }).click();
  await expect(page.getByText('Added 1 problem.')).toBeVisible();
  expect(added).toEqual([{ problem_ids: [1] }]);
});

// The contest list narrows by status and deletes the contests picked once
// the admin confirms how many.
test('contests filter by status and delete picked contests together', async ({
  page,
}) => {
  await mockApi(page, 'admin');
  const listed: URL[] = [];
  await page.route(/\/api\/v1\/contests\?/, (route) => {
    listed.push(new URL(route.request().url()));
    return route.fallback();
  });
  const deleted: unknown[] = [];
  await page.route(/\/api\/v1\/contests\/bulk$/, (route) => {
    deleted.push(route.request().postDataJSON());
    return route.fulfill({ json: { done: [2], refused: [] } });
  });

  await page.goto('/contests');
  await page.getByRole('button', { name: 'Any status' }).click();
  await page.getByRole('menuitem', { name: 'Upcoming' }).click();
  await expect(page).toHaveURL(/phase=upcoming/);
  await expect
    .poll(() => listed.at(-1)?.searchParams.get('phase'))
    .toBe('upcoming');

  await page.getByLabel('Select Upcoming Qualifier').check();
  const bar = page.getByRole('region', { name: 'Selection' });
  await bar.getByRole('button', { name: 'Delete' }).click();
  const dialog = page.getByRole('dialog');
  await expect(dialog).toContainText('Delete 1 contest?');
  await dialog.getByRole('button', { name: 'Delete 1 contest' }).click();
  await expect(page.getByText('Deleted 1 contest.')).toBeVisible();
  expect(deleted).toEqual([{ contest_ids: [2] }]);
  await expect(bar).toBeHidden();
});

// The user list narrows by role and changes the role of the users picked
// together; the admin's own account is never one of them.
test('users filter by role and take a role together, never the admin themselves', async ({
  page,
}) => {
  await mockApi(page, 'admin');
  await page.route(/\/api\/v1\/roles$/, (route) =>
    route.fulfill({ json: ['admin', 'contestant', 'problem_setter'] }),
  );
  const changed: unknown[] = [];
  await page.route(/\/api\/v1\/users\/bulk\/roles$/, (route) => {
    changed.push(route.request().postDataJSON());
    return route.fulfill({ json: { done: [2], refused: [] } });
  });

  await page.goto('/admin/users');
  await expect(page.getByLabel('Select admin')).toBeDisabled();
  await page.getByRole('button', { name: 'Any role' }).click();
  await page.getByRole('menuitem', { name: 'Contestant' }).click();
  await expect(page).toHaveURL(/role=contestant/);
  await expect(page.getByLabel('Select admin')).toBeHidden();

  await page.getByLabel('Select alice').check();
  const bar = page.getByRole('region', { name: 'Selection' });
  await bar.getByRole('button', { name: 'Give role' }).click();
  await page.getByRole('menuitem', { name: 'Problem setter' }).click();
  const dialog = page.getByRole('dialog');
  await expect(dialog).toContainText('Give 1 user the role Problem setter?');
  await dialog.getByRole('button', { name: 'Give Problem setter' }).click();
  await expect(
    page.getByText('Gave 1 user the role Problem setter.'),
  ).toBeVisible();
  expect(changed).toEqual([
    { user_ids: [2], role: 'problem_setter', action: 'add' },
  ]);
});
