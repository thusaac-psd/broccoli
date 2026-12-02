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
    'Created 500 of 700 users.',
  );
  await expect(
    page.getByText('Users 501–700 (seat_500–seat_699):'),
  ).toBeVisible();
  await expect(page.getByText(/not created\./)).toBeVisible();
  await expect(
    page.getByText(/If a retry says a username is taken/),
  ).toHaveCount(0);
  await expect(
    page.getByRole('cell', { name: 'seat_499' }).first(),
  ).toBeVisible();
  const [download] = await Promise.all([
    page.waitForEvent('download'),
    page.getByRole('button', { name: 'Download credentials' }).click(),
  ]);
  expect(download.suggestedFilename()).toBe('user-credentials.csv');
  const text = await (await download.createReadStream()).toArray();
  const saved = Buffer.concat(text).toString('utf8');
  expect(saved.startsWith('\uFEFFusername,display_name,password\r\n')).toBe(
    true,
  );
  expect(saved.trimEnd().split('\r\n')).toHaveLength(501);
  expect(sent).toBe(2);
});

// A batch whose answer is lost may have been created, so the import is no
// success: the dialog keeps the credentials it has, lists the batches left,
// and a retry sends exactly those batches again until every one is created.
test('a batch whose answer is lost is never reported as created, and a retry sends exactly the rest', async ({
  page,
}) => {
  await page.clock.install({ time: NOW });
  await mockApi(page, 'admin');
  const sent: string[] = [];
  let dropSecond = true;
  await page.route(/\/api\/v1\/users\/bulk$/, async (route) => {
    const { users } = route.request().postDataJSON() as {
      users: { username: string; display_name: string }[];
    };
    sent.push(`${users[0].username}+${users.length}`);
    if (users[0].username === 'seat_500' && dropSecond) {
      dropSecond = false;
      return route.abort('connectionreset');
    }
    return route.fulfill({
      status: 201,
      json: users.map((user, i) => ({
        id: 1000 * sent.length + i,
        username: user.username,
        display_name: user.display_name,
        created_at: new Date(NOW).toISOString(),
        roles: ['contestant'],
        password: 'generated_pw_123',
      })),
    });
  });
  const csv = Array.from({ length: 1200 }, (_, i) => `seat_${i}`).join('\n');

  await page.goto('/admin/users');
  await page.getByRole('button', { name: 'Create users' }).click();
  await page.getByRole('tab', { name: 'Bulk import' }).click();
  await page.getByRole('textbox', { name: /CSV roster/ }).fill(csv);
  await page.getByRole('button', { name: 'Preview' }).click();
  await page.getByRole('button', { name: 'Create all users' }).click();

  await expect(page.getByRole('alert')).toContainText(
    'Created 500 of 1200 users.',
  );
  await expect(page.getByText('Created 1,200 users.')).toHaveCount(0);
  await expect(
    page.getByText('Users 501–1000 (seat_500–seat_999):'),
  ).toBeVisible();
  await expect(
    page.getByText(/result unknown, the response was lost/),
  ).toBeVisible();
  await expect(
    page.getByText('Users 1001–1200 (seat_1000–seat_1199):'),
  ).toBeVisible();
  await expect(
    page.getByText(/If a retry says a username is taken/),
  ).toBeVisible();
  expect(sent).toEqual(['seat_0+500', 'seat_500+500']);

  await page
    .getByRole('button', { name: 'Retry the users not created' })
    .click();
  await expect(page.getByRole('status')).toHaveText('Created 1,200 users.');
  expect(sent).toEqual([
    'seat_0+500',
    'seat_500+500',
    'seat_500+500',
    'seat_1000+200',
  ]);
  await expect(
    page.getByRole('cell', { name: 'seat_1199' }).first(),
  ).toBeVisible();
});
