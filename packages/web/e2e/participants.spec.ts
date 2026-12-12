import { expect, test } from '@playwright/test';

import { mockApi, NOW, pageOf } from './api';

const people = Array.from({ length: 3 }, (_, i) => ({
  user_id: 100 + i,
  username: `team_${i}`,
  display_name: `Team ${i}`,
  is_deleted: false,
  registered_at: new Date(NOW - i * 60_000).toISOString(),
  start_offset_seconds: 0,
  room: i === 0 ? 'Hall B' : null,
  seat: i === 0 ? 'B12' : null,
}));

test.beforeEach(async ({ page }) => {
  await mockApi(page, 'admin');
  await page.route('**/api/v1/contests/1/participants', (route) =>
    route.fulfill({ json: people }),
  );
  await page.route('**/api/v1/contests/1/participants/roster?**', (route) =>
    route.fulfill({ json: pageOf(people, new URL(route.request().url())) }),
  );
});

test('the list, the time log and the batch changes are the views, and adding or seating opens from the list with a way back', async ({
  page,
}) => {
  await page.goto('/contests/1?manage=participants');
  const dialog = page.getByRole('dialog');
  await expect(
    dialog.getByRole('heading', { name: 'Manage contestants' }),
  ).toBeVisible();
  await expect(dialog.getByRole('tab')).toHaveText([
    'Contestants',
    'Time log',
    'Batch changes',
  ]);
  await expect(dialog.getByText('team_0')).toBeVisible();

  await dialog.getByRole('button', { name: 'Add contestants' }).click();
  const items = page.getByRole('menuitem');
  await expect(items).toHaveCount(3);
  await items.filter({ hasText: 'Enroll from a CSV roster' }).click();
  await expect(
    dialog.getByRole('heading', { name: 'Enroll from a CSV roster' }),
  ).toBeVisible();
  // An open action leaves the views behind.
  await expect(dialog.getByRole('tab')).toHaveCount(0);

  await dialog.getByRole('button', { name: 'Back to contestants' }).click();
  await expect(dialog.getByText('team_0')).toBeVisible();

  await dialog.getByRole('button', { name: 'Import seat plan' }).click();
  await expect(
    dialog.getByRole('heading', { name: 'Import seat plan' }),
  ).toBeVisible();
});

test('a batch change is previewed before it is applied, and the applied one can be undone', async ({
  page,
}) => {
  const sent: { dry_run?: boolean; targets: unknown; action: unknown }[] = [];
  await page.route('**/api/v1/contests/1/participants/batch', (route) => {
    const body = route.request().postDataJSON();
    sent.push(body);
    route.fulfill({
      json: {
        applied: !body.dry_run,
        batch_id: body.dry_run ? null : 7,
        changes: [
          {
            user_id: 900,
            username: 'newcomer',
            display_name: 'Newcomer',
            before: null,
            after: { room: null, seat: null },
          },
        ],
        unchanged: [{ user_id: 1, username: 'team_0', display_name: 'Team 0' }],
        kept: [],
        not_found: ['ghost'],
      },
    });
  });
  await page.goto('/contests/1?manage=participants');
  const manage = page.getByRole('dialog');
  await manage.getByRole('button', { name: 'Batch change' }).click();
  const batch = page.getByRole('dialog', { name: 'Change many contestants' });
  await batch.getByLabel('Usernames').fill('newcomer\nteam_0\nghost');
  await expect(batch.getByText('3 usernames')).toBeVisible();
  await batch.getByRole('button', { name: 'Preview' }).click();
  await expect(batch.getByText('newcomer', { exact: true })).toBeVisible();
  await expect(batch.getByText('ghost', { exact: true })).toBeVisible();
  expect(sent).toEqual([
    {
      targets: { by: 'usernames', usernames: ['newcomer', 'team_0', 'ghost'] },
      action: { kind: 'enroll' },
      dry_run: true,
    },
  ]);

  await batch.getByRole('button', { name: 'Apply to 1 contestant' }).click();
  await expect(batch.getByRole('button', { name: 'Undo' })).toBeVisible();
  expect(sent[1]?.dry_run).toBe(false);
});

test('a link to the seats opens the seat plan import', async ({ page }) => {
  await page.goto('/contests/1?manage=seats');
  await expect(
    page.getByRole('dialog').getByRole('heading', { name: 'Import seat plan' }),
  ).toBeVisible();
});

test('a CSV roster gives enrolled teams the names it lists', async ({
  page,
}) => {
  // The accounts were made with only a username, so each one's name is it.
  const accounts = people.map((p) => ({
    id: p.user_id,
    username: p.username,
    display_name: p.username,
    roles: ['contestant'],
    has_password: true,
    created_at: new Date(NOW).toISOString(),
  }));
  await page.route('**/api/v1/users?**', (route) =>
    route.fulfill({ json: pageOf(accounts, new URL(route.request().url())) }),
  );
  const renamed: { id: string; body: unknown }[] = [];
  await page.route(/\/api\/v1\/users\/\d+$/, async (route) => {
    const request = route.request();
    if (request.method() !== 'PATCH') return route.fallback();
    const id = new URL(request.url()).pathname.split('/').pop()!;
    renamed.push({ id, body: request.postDataJSON() });
    await route.fulfill({ json: { ...accounts[0], id: Number(id) } });
  });

  await page.goto('/contests/1?manage=participants');
  const dialog = page.getByRole('dialog');
  await dialog.getByRole('button', { name: 'Add contestants' }).click();
  await page
    .getByRole('menuitem')
    .filter({ hasText: 'Enroll from a CSV roster' })
    .click();
  await dialog
    .getByRole('textbox', { name: 'CSV roster' })
    .fill(
      'username,display_name\nteam_0,清华一队\nteam_1,team_1\nteam_2,Team Two\n',
    );
  await dialog.getByRole('button', { name: 'Preview' }).click();

  const renames = dialog.getByText('Display names to update').locator('..');
  await expect(renames.getByText('team_0 → 清华一队')).toBeVisible();
  await expect(renames.getByText('team_2 → Team Two')).toBeVisible();
  await expect(renames.getByText('team_1 →')).toHaveCount(0);

  // Every team is enrolled already: confirming only renames them.
  await dialog.getByRole('button', { name: 'Confirm' }).click();
  await expect(dialog.getByText('Names updated')).toBeVisible();
  expect(renamed.sort((a, b) => a.id.localeCompare(b.id))).toEqual([
    { id: '100', body: { display_name: '清华一队' } },
    { id: '102', body: { display_name: 'Team Two' } },
  ]);
});
