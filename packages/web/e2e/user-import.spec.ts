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

// Excel's plain "CSV" is GBK on a Chinese Windows and Windows-1252 on a
// Western one. Read as UTF-8, every name in another script would be stored as
// `�`, so such a file is refused with the way to fix it, and the same roster
// saved as UTF-8 keeps `ØUUU` and `第一队` as typed.
test('a roster file not saved as UTF-8 is refused instead of garbling names', async ({
  page,
}) => {
  await page.clock.install({ time: NOW });
  await mockApi(page, 'admin');
  const header = new TextEncoder().encode('username,display_name\nteam1,');
  // `ØUUU` in Windows-1252, then `\nteam2,第一队` with the name in GBK.
  const legacy = Buffer.from([
    ...header,
    0xd8,
    0x55,
    0x55,
    0x55,
    ...new TextEncoder().encode('\nteam2,'),
    0xb5,
    0xda,
    0xd2,
    0xbb,
    0xb6,
    0xd3,
  ]);

  await page.goto('/admin/users');
  await page.getByRole('button', { name: 'Create users' }).click();
  await page.getByRole('tab', { name: 'Bulk import' }).click();
  const file = page.getByLabel('CSV or JSON file');
  await file.setInputFiles({
    name: 'roster.csv',
    mimeType: 'text/csv',
    buffer: legacy,
  });
  await expect(page.getByRole('alert')).toContainText('CSV UTF-8');
  await expect(page.getByRole('textbox', { name: /CSV roster/ })).toHaveValue(
    '',
  );

  await file.setInputFiles({
    name: 'roster.csv',
    mimeType: 'text/csv',
    buffer: Buffer.from('﻿username,display_name\nteam1,ØUUU\nteam2,第一队\n'),
  });
  await expect(page.getByRole('alert')).toHaveCount(0);
  await page.getByRole('button', { name: 'Preview' }).click();
  await expect(page.getByText('ØUUU').first()).toBeVisible();
  await expect(page.getByText('第一队').first()).toBeVisible();
});

// The passwords of accounts just created are shown only here, so leaving the
// page asks like closing the dialog does.
test('the browser’s Back asks before it leaves passwords not downloaded', async ({
  page,
}) => {
  await mockApi(page, 'admin');
  await page.route(/\/api\/v1\/users\/bulk$/, (route) =>
    route.fulfill({
      status: 201,
      json: [
        {
          id: 100,
          username: 'seat_1',
          display_name: 'seat_1',
          created_at: new Date(NOW).toISOString(),
          roles: ['contestant'],
          password: 'generated_pw_123',
        },
      ],
    }),
  );
  await page.goto('/contests');
  await expect(page.getByRole('heading', { level: 1 })).toBeVisible();
  await page.evaluate(() => {
    window.history.pushState({ idx: 1 }, '', '/admin/users');
    window.dispatchEvent(new PopStateEvent('popstate', { state: { idx: 1 } }));
  });
  await page.getByRole('button', { name: 'Create users' }).click();
  await page.getByRole('tab', { name: 'Bulk import' }).click();
  await page.getByRole('textbox', { name: /CSV roster/ }).fill('seat_1');
  await page.getByRole('button', { name: 'Preview' }).click();
  await page.getByRole('button', { name: 'Create all users' }).click();
  await expect(
    page.getByRole('cell', { name: 'seat_1' }).first(),
  ).toBeVisible();

  await page.evaluate(() => window.history.back());
  const ask = page.getByRole('dialog', {
    name: 'Close without downloading the passwords?',
  });
  await ask.getByRole('button', { name: 'Close anyway' }).click();
  await expect(page).toHaveURL(/\/contests$/);
});
