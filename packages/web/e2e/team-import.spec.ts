import { expect, type Page, test } from '@playwright/test';

import { mockApi, NOW, pageOf } from './api';

const participant = (i: number, room: string | null, seat: string | null) => ({
  user_id: 100 + i,
  username: `team_${i}`,
  display_name: `Team ${i}`,
  is_deleted: false,
  registered_at: new Date(NOW).toISOString(),
  start_offset_seconds: 0,
  room,
  seat,
  members: [],
});

const people = [
  participant(0, 'Hall A', 'A1'),
  participant(1, 'Hall A', 'A2'),
  participant(2, 'Hall A', 'a2'),
  participant(3, 'hall a', 'B1'),
  participant(4, 'Hall B', '7'),
  participant(5, null, null),
];

async function mockContest(page: Page, enrolled = people) {
  await mockApi(page, 'admin');
  await page.route('**/api/v1/contests/1/participants', (route) =>
    route.fulfill({ json: enrolled }),
  );
  await page.route('**/api/v1/contests/1/participants/roster?**', (route) =>
    route.fulfill({ json: pageOf(enrolled, new URL(route.request().url())) }),
  );
}

test('the seating draws each room, names what is wrong with it, and finds a team', async ({
  page,
}) => {
  await mockContest(page);
  await page.goto('/contests/1?manage=seats');
  const dialog = page.getByRole('dialog');
  const issues = dialog.getByRole('alert');
  await expect(issues.getByText('2 problems with the seating')).toBeVisible();
  await expect(
    issues.getByText('Hall A · A2 is given to team_1 and team_2.'),
  ).toBeVisible();
  await expect(
    issues.getByText(
      '“Hall A” and “hall a” look like one room spelled differently.',
    ),
  ).toBeVisible();

  // Rooms in order, each with its teams; the teams with no room last.
  await expect(dialog.getByRole('tab', { name: /hall|room/i })).toHaveText([
    'Hall A3',
    'hall a1',
    'Hall B1',
    'No room1',
  ]);
  const chart = dialog.getByRole('tabpanel', { name: 'Hall A' });
  await expect(chart.locator('[data-seat]')).toHaveCount(2);
  await expect(chart.locator('[data-seat="A2"]')).toContainText('2 teams');

  await dialog.getByPlaceholder('Find a team or seat').fill('team 0');
  await expect(chart.locator('[data-seat="A1"]')).toHaveCSS('opacity', '1');
  await expect(chart.locator('[data-seat="A2"]')).not.toHaveCSS('opacity', '1');

  await dialog.getByRole('tab', { name: 'Hall B' }).click();
  await expect(
    dialog.getByRole('tabpanel', { name: 'Hall B' }).locator('[data-seat]'),
  ).toHaveText(['7Team 4']);
});

test('printing a room puts only its chart on the page', async ({ page }) => {
  await mockContest(page);
  await page.addInitScript(() => {
    window.print = () => {
      (window as unknown as { printed: string }).printed =
        document.querySelector('.print-sheet')?.textContent ?? '';
      window.dispatchEvent(new Event('afterprint'));
    };
  });
  await page.goto('/contests/1?manage=seats');
  const dialog = page.getByRole('dialog');
  await dialog.locator('button[aria-haspopup="menu"]').click();
  await page.getByRole('menuitem', { name: 'Hall A only' }).click();
  await expect
    .poll(() =>
      page.evaluate(() => (window as unknown as { printed: string }).printed),
    )
    .toContain('Hall A');
  const printed = await page.evaluate(
    () => (window as unknown as { printed: string }).printed,
  );
  expect(printed).toContain('Team 0');
  expect(printed).not.toContain('Team 4');
  // The sheet leaves the page once printed.
  await expect(page.locator('.print-sheet')).toHaveCount(0);
});

test('one sheet creates the missing accounts, enrols and seats the teams, and hands over the new sign-ins', async ({
  page,
}) => {
  await mockContest(page);
  // team_0 is enrolled, old_1 has an account, new_1 and new_2 have none.
  const accounts = [
    { id: 100, username: 'team_0', display_name: 'Team 0' },
    { id: 7, username: 'old_1', display_name: 'Old One' },
  ].map((a) => ({
    ...a,
    roles: ['contestant'],
    has_password: true,
    created_at: new Date(NOW).toISOString(),
  }));
  await page.route('**/api/v1/users?**', (route) => {
    const url = new URL(route.request().url());
    const names = (url.searchParams.get('usernames') ?? '').split(',');
    return route.fulfill({
      json: pageOf(
        accounts.filter((a) => names.includes(a.username)),
        url,
      ),
    });
  });
  const sent: { url: string; body: unknown }[] = [];
  await page.route('**/api/v1/contests/1/participants/bulk', (route) => {
    const body = route.request().postDataJSON();
    sent.push({ url: 'bulk', body });
    return route.fulfill({
      json: {
        added: [{ user_id: 7, username: 'old_1', display_name: 'Old One' }],
        created: [
          {
            user_id: 201,
            username: 'new_1',
            display_name: 'New One',
            password: 'given_pass_1',
          },
          {
            user_id: 202,
            username: 'new_2',
            display_name: 'new_2',
            password: 'aB3$kLm9xQ2z',
          },
        ],
        already_enrolled: [],
        not_found: [],
      },
    });
  });
  await page.route('**/api/v1/contests/1/participants/seats', (route) => {
    const body = route.request().postDataJSON();
    sent.push({ url: 'seats', body });
    return route.fulfill({ json: { updated: 4, not_enrolled: [] } });
  });

  await page.goto('/contests/1?manage=participants');
  const dialog = page.getByRole('dialog');
  await dialog.getByRole('button', { name: 'Import teams' }).click();
  await dialog.getByRole('button', { name: 'Paste instead' }).click();
  await dialog
    .getByRole('textbox', { name: 'Paste instead' })
    .fill(
      [
        'username,display_name,password,room,seat,hostname,coach',
        'new_1,New One,given_pass_1,Hall A,A1,hall-a-01,Dr. Li',
        'new_2,,,Hall A,A3,hall-a-03,',
        'old_1,,,Hall B,8,,',
        'team_0,,,Hall B,9,,',
        'bad name,,,,,,',
      ].join('\n'),
    );
  await dialog.getByRole('button', { name: 'Preview' }).click();

  await expect(dialog.getByText('Columns not read: coach.')).toBeVisible();
  await expect(
    dialog.getByText('1 new account gets a generated password', {
      exact: false,
    }),
  ).toBeVisible();
  await expect(
    dialog.getByText('1 enrolled team moves to another seat.'),
  ).toBeVisible();
  // The new team lands on the seat team_0 leaves, so nothing clashes there,
  // while the clash the contest already has still shows.
  await expect(
    dialog.getByRole('alert').getByText('Hall A · A2 is given to'),
  ).toBeVisible();
  await expect(dialog.getByRole('alert').getByText('A1 is given')).toHaveCount(
    0,
  );
  const rows = dialog.getByRole('row');
  await expect(rows.filter({ hasText: 'new_1' })).toContainText('New account');
  await expect(rows.filter({ hasText: 'old_1' })).toContainText('Enroll');
  await expect(rows.filter({ hasText: 'team_0' })).toContainText(
    'Hall A · A1Hall B · 9',
  );
  await dialog.getByRole('tab', { name: 'Skipped (1)' }).click();
  await expect(dialog.getByText('Invalid username')).toBeVisible();
  await dialog.getByRole('tab', { name: 'Seat chart' }).click();
  await expect(
    dialog
      .getByRole('tabpanel', { name: 'Hall A' })
      .locator('[data-seat="A1"]'),
  ).toContainText('New One');

  await dialog.getByRole('button', { name: 'Import 4 teams' }).click();
  await expect(dialog.getByText('Teams imported')).toBeVisible();
  expect(sent.map((s) => s.url)).toEqual(['bulk', 'seats']);
  expect(sent[0]!.body).toEqual({
    usernames: ['old_1'],
    create_users: [
      { username: 'new_1', display_name: 'New One', password: 'given_pass_1' },
      { username: 'new_2' },
    ],
  });
  expect(
    (sent[1]!.body as { seats: Record<string, unknown>[] }).seats.map((s) => [
      s.username,
      s.room,
      s.seat,
      s.machine,
    ]),
  ).toEqual([
    ['new_1', 'Hall A', 'A1', 'hall-a-01'],
    ['new_2', 'Hall A', 'A3', 'hall-a-03'],
    ['old_1', 'Hall B', '8', null],
    ['team_0', 'Hall B', '9', null],
  ]);

  // The passwords are shown only here: closing first asks.
  await page.keyboard.press('Escape');
  await expect(
    page.getByRole('button', { name: 'Close anyway' }),
  ).toBeVisible();
  await page.getByRole('button', { name: 'Cancel' }).click();

  const download = page.waitForEvent('download');
  await dialog.getByRole('button', { name: 'Download credentials' }).click();
  const file = await (await download).createReadStream();
  let csv = '';
  for await (const chunk of file) csv += chunk;
  expect(
    csv
      .replace(/^\uFEFF/, '')
      .trim()
      .split(/\r?\n/),
  ).toEqual([
    'username,display_name,password,room,seat',
    'new_1,New One,given_pass_1,Hall A,A1',
    'new_2,new_2,aB3$kLm9xQ2z,Hall A,A3',
  ]);
  await expect(
    dialog.getByText("Downloaded, with each team's room and seat."),
  ).toBeVisible();
  await page.keyboard.press('Escape');
  await expect(dialog).toBeHidden();
});
