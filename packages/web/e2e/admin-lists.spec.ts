import {
  expect,
  mockApi,
  numberedPage,
  openFilters,
  problemRow,
  test,
} from './api';
import plugin from './fixture-plugin.json' with { type: 'json' };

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
    return route.fulfill({ json: numberedPage([3, 2, 1].map(problemRow)) });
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
  await openFilters(page);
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
      'Skipped 1: Shortest Path on a Very Long Named Grid Problem (part of a contest)',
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
  await openFilters(page);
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
  await openFilters(page);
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

// An admin's own account is not theirs to delete, and changing its password
// or roles ends their session, so both say so. A password is set as typed.
test('an admin is not offered to delete themselves, and is told what signs them out', async ({
  page,
}) => {
  await mockApi(page, 'admin');
  const saved: unknown[] = [];
  await page.route(/\/api\/v1\/users\/2$/, (route) => {
    if (route.request().method() !== 'PATCH') return route.fallback();
    saved.push(route.request().postDataJSON());
    return route.fulfill({
      json: {
        id: 2,
        username: 'alice',
        display_name: 'Alice',
        roles: ['contestant'],
        has_password: true,
        created_at: '2026-01-01T00:00:00Z',
      },
    });
  });
  await page.goto('/admin/users');
  const actions = (name: string) =>
    page
      .getByRole('row')
      .filter({ has: page.getByLabel(`Select ${name}`) })
      .getByRole('button', { name: 'Actions' });

  await actions('admin').click();
  await expect(page.getByRole('menuitem', { name: 'Edit user' })).toBeVisible();
  await expect(page.getByRole('menuitem', { name: 'Delete' })).toHaveCount(0);
  await page.getByRole('menuitem', { name: 'Edit user' }).click();
  const dialog = page.getByRole('dialog');
  await expect(dialog).toContainText('Changing its password signs you out.');
  await dialog.getByRole('button', { name: 'Cancel' }).click();

  await actions('alice').click();
  await expect(page.getByRole('menuitem', { name: 'Delete' })).toBeVisible();
  await page.getByRole('menuitem', { name: 'Edit user' }).click();
  await expect(dialog).not.toContainText('signs you out');
  await dialog.getByLabel('New password (optional)').fill(' spaced pass ');
  await dialog.getByRole('button', { name: 'Save changes' }).click();
  await expect.poll(() => saved).toEqual([{ password: ' spaced pass ' }]);
});

// The plugin list narrows by name and status, and enables the plugins picked
// one after another, saying how many it changed and which it could not.
test('plugins filter by name and status and enable picked plugins together', async ({
  page,
}) => {
  await mockApi(page, 'admin');
  const fleet = (state: string) => ({ ...plugin.fleet, state });
  await page.route('**/api/v1/admin/plugins', (route) =>
    route.fulfill({
      json: [
        {
          ...plugin,
          id: 'zeta-tools',
          name: 'Zeta Toolkit',
          config_schemas: [],
        },
        {
          ...plugin,
          id: 'theta-checks',
          name: 'Theta Checks',
          enabled: false,
          fleet: fleet('disabled'),
          config_schemas: [],
        },
        {
          ...plugin,
          id: 'omega-lang',
          name: 'Omega Language',
          enabled: false,
          fleet: fleet('disabled'),
          config_schemas: [],
        },
      ],
    }),
  );
  const enabled: string[] = [];
  await page.route(/\/api\/v1\/admin\/plugins\/([a-z-]+)\/enable$/, (route) => {
    const id = /plugins\/([a-z-]+)\/enable/.exec(route.request().url())![1];
    enabled.push(id);
    return id === 'omega-lang'
      ? route.fulfill({
          status: 409,
          json: {
            code: 'CONFLICT',
            message: 'Its files are missing on a server',
          },
        })
      : route.fulfill({ json: { id, enabled: true } });
  });

  await page.goto('/admin/plugins');
  await page
    .getByRole('searchbox', { name: 'Search by name or ID' })
    .fill('toolkit');
  await expect(page.getByLabel('Select Zeta Toolkit')).toBeVisible();
  await expect(page.getByLabel('Select Theta Checks')).toBeHidden();
  await openFilters(page);
  await page.getByRole('button', { name: 'Clear filters' }).click();
  await page.getByRole('button', { name: 'Any status' }).click();
  await page.getByRole('menuitem', { name: 'Disabled' }).click();
  await expect(page).toHaveURL(/status=disabled/);
  await expect(page.getByLabel('Select Zeta Toolkit')).toBeHidden();

  await page.getByLabel('Select Theta Checks').check();
  await page.getByLabel('Select Omega Language').check();
  const bar = page.getByRole('region', { name: 'Selection' });
  await bar.getByRole('button', { name: 'Enable 2' }).click();
  await expect(page.getByText('Enabled 1 plugin.')).toBeVisible();
  await expect(
    page.getByText('1 plugin could not be changed: Omega Language ('),
  ).toBeVisible();
  expect(enabled).toEqual(['theta-checks', 'omega-lang']);
  await expect(bar).toContainText('1 selected');
});

// A pick lasts while the list shows the same problems: another filter or a
// search shows others, and drops the pick, so an action never reaches a
// problem out of sight. A delete the server fails partway still refreshes
// the list, which then shows what it took.
test('a pick is dropped when the list shows other problems, and a failed bulk action still refreshes it', async ({
  page,
}) => {
  await mockApi(page, 'admin');
  let reads = 0;
  await page.route(/\/api\/v1\/problems\?/, (route) => {
    reads++;
    return route.fulfill({ json: numberedPage([3, 2, 1].map(problemRow)) });
  });
  await page.route(/\/api\/v1\/problems\/bulk$/, (route) =>
    route.fulfill({
      status: 503,
      json: { code: 'DATABASE_UNAVAILABLE', message: 'down' },
    }),
  );
  await page.goto('/problems');
  await page.getByLabel('Select Matrix').check();
  const bar = page.getByRole('region', { name: 'Selection' });
  await expect(bar).toContainText('1 selected');

  const before = reads;
  await bar.getByRole('button', { name: 'Delete' }).click();
  await page
    .getByRole('dialog')
    .getByRole('button', { name: 'Delete 1 problem' })
    .click();
  await expect.poll(() => reads).toBeGreaterThan(before);
  // The list refreshes before the failure settles, and the dialog ignores
  // Escape while its action runs: wait for the failure it shows.
  const dialog = page.getByRole('dialog');
  await expect(dialog.getByRole('alert')).toBeVisible();

  await page.keyboard.press('Escape');
  await expect(dialog).toBeHidden();
  await openFilters(page);
  await page.getByRole('button', { name: 'Any visibility' }).click();
  await page.getByRole('menuitem', { name: 'Hidden' }).click();
  await expect(page).toHaveURL(/visibility=hidden/);
  await expect(bar).toBeHidden();
});

test('a bulk delete whose connection drops still refreshes the list', async ({
  page,
}) => {
  await mockApi(page, 'admin');
  let reads = 0;
  await page.route(/\/api\/v1\/problems\?/, (route) => {
    reads++;
    return route.fulfill({ json: numberedPage([3, 2, 1].map(problemRow)) });
  });
  // The server may have deleted before the connection dropped.
  await page.route(/\/api\/v1\/problems\/bulk$/, (route) =>
    route.abort('connectionreset'),
  );
  await page.goto('/problems');
  await page.getByLabel('Select Matrix').check();
  const bar = page.getByRole('region', { name: 'Selection' });
  const before = reads;
  await bar.getByRole('button', { name: 'Delete' }).click();
  await page
    .getByRole('dialog')
    .getByRole('button', { name: 'Delete 1 problem' })
    .click();
  await expect.poll(() => reads).toBeGreaterThan(before);
});
