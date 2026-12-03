import { expect, test } from '@playwright/test';

import { mockApi, NOW } from './api';

// An organizer imports a whole round's roster from one CSV: the dialog reads
// it in the browser and sends it in batches the server takes, one after
// another, and hands back every account's credentials.
test('a CSV roster larger than one request is imported in one go', async ({
  page,
}) => {
  await page.clock.install({ time: NOW });
  await mockApi(page, 'admin');
  const batches: number[] = [];
  let nextId = 100;
  await page.route(/\/api\/v1\/users\/bulk$/, async (route) => {
    const { users } = route.request().postDataJSON() as {
      users: { username: string; display_name: string; password?: string }[];
    };
    batches.push(users.length);
    return route.fulfill({
      status: 201,
      json: users.map((user) => ({
        id: nextId++,
        username: user.username,
        display_name: user.display_name,
        created_at: new Date(NOW).toISOString(),
        roles: ['contestant'],
        password: user.password ?? 'generated_pw_123',
      })),
    });
  });
  const rows = Array.from(
    { length: 1200 },
    (_, i) => `seat_${String(i).padStart(4, '0')},"Seat ${i}, Lab B",`,
  );
  const csv = ['username,display_name,password', ...rows].join('\n');

  await page.goto('/admin/users');
  await page.getByRole('button', { name: 'Create users' }).click();
  await page.getByRole('tab', { name: 'Bulk import' }).click();
  await page.getByRole('textbox', { name: /CSV roster/ }).fill(csv);
  await page.getByRole('button', { name: 'Preview' }).click();
  await expect(page.getByText('1,200 users will be created.')).toBeVisible();
  await expect(page.getByText('Seat 1199, Lab B').first()).toBeVisible();
  await page.getByRole('button', { name: 'Create all users' }).click();

  await expect(page.getByRole('status')).toHaveText('Created 1,200 users.');
  expect(batches.reduce((a, b) => a + b, 0)).toBe(1200);
  expect(batches.length).toBeGreaterThan(1);
  await expect(page.getByRole('cell', { name: 'seat_1199' })).toBeVisible();
});

// A batch the server refuses stops the import, and the accounts the batches
// before it created are not lost: their credentials are on screen, and the
// failure says how many of the roster those are.
test('a roster whose second batch is refused keeps the first batch’s credentials', async ({
  page,
}) => {
  await page.clock.install({ time: NOW });
  await mockApi(page, 'admin');
  let sent = 0;
  await page.route(/\/api\/v1\/users\/bulk$/, async (route) => {
    sent += 1;
    const { users } = route.request().postDataJSON() as {
      users: { username: string; display_name: string }[];
    };
    if (sent > 1) {
      return route.fulfill({
        status: 409,
        json: {
          code: 'USERNAME_TAKEN',
          message: 'taken',
          details: { usernames: [users[0].username] },
        },
      });
    }
    return route.fulfill({
      status: 201,
      json: users.map((user, i) => ({
        id: 100 + i,
        username: user.username,
        display_name: user.display_name,
        created_at: new Date(NOW).toISOString(),
        roles: ['contestant'],
        password: 'generated_pw_123',
      })),
    });
  });
  const csv = Array.from({ length: 700 }, (_, i) => `seat_${i}`).join('\n');

  await page.goto('/admin/users');
  await page.getByRole('button', { name: 'Create users' }).click();
  await page.getByRole('tab', { name: 'Bulk import' }).click();
  await page.getByRole('textbox', { name: /CSV roster/ }).fill(csv);
  await page.getByRole('button', { name: 'Preview' }).click();
  await page.getByRole('button', { name: 'Create all users' }).click();

  await expect(page.getByRole('alert')).toContainText(
    'Created 500 of 700 users; the rest were not created.',
  );
  await expect(
    page.getByRole('cell', { name: 'seat_499' }).first(),
  ).toBeVisible();
  await expect(
    page.getByRole('button', { name: 'Download credentials' }),
  ).toBeVisible();
  expect(sent).toBe(2);
});
