import { expect, type Page, test } from '@playwright/test';

import { mockApi, NOW, pageOf, participant } from './api';

// Where a contest's teams sit: the room charts, on the screen and on the
// sheet for the door.

const seated = (
  username: string,
  room: string | null,
  seat: string | null,
  more: Record<string, unknown> = {},
) => ({
  ...participant(Number(username.replace(/\D/g, '')) + 100, username),
  display_name: username.replace('_', ' '),
  registered_at: new Date(NOW).toISOString(),
  room,
  seat,
  ...more,
});

/** A room of rows as long as `lengths` says: row A first. */
let nextTeam = 0;
const room = (name: string, lengths: number[]) =>
  lengths.flatMap((length, row) =>
    Array.from({ length }, (_, i) =>
      seated(
        `team_${(nextTeam += 1)}`,
        name,
        `${String.fromCharCode(65 + row)}${i + 1}`,
      ),
    ),
  );

async function openSeating(page: Page, people: { username: string }[]) {
  await mockApi(page, 'admin');
  await page.route('**/api/v1/contests/1/participants', (route) =>
    route.fulfill({ json: people }),
  );
  await page.route('**/api/v1/contests/1/participants/roster?**', (route) =>
    route.fulfill({ json: pageOf(people, new URL(route.request().url())) }),
  );
  // The sheet stays up as it does while the browser's print dialog is open.
  await page.addInitScript(() => {
    window.print = () => {};
  });
  await page.goto('/contests/1?manage=seats');
  await expect(page.getByRole('dialog').getByRole('tabpanel')).not.toHaveCount(
    0,
  );
}

/** Opens the print menu and picks `item`. */
async function print(page: Page, item: string) {
  await page
    .getByRole('dialog')
    .locator('button[aria-haspopup="menu"]')
    .click();
  await page.getByRole('menuitem', { name: item }).click();
  // The sheet as it is laid out on paper: the one thing on the page.
  await page.addStyleTag({
    content:
      'body > :not(.print-sheet) { display: none !important; }' +
      '.print-sheet { display: block !important; }',
  });
}

/** Where each row's letter stands against the row's first seat. */
async function expectLettersLeadRows(page: Page, scope: string) {
  const chart = page.locator(scope);
  let left: number | null = null;
  for (const letter of ['A', 'B', 'C']) {
    const label = (await chart
      .getByText(letter, { exact: true })
      .boundingBox())!;
    const seat = (await chart
      .locator(`[data-seat="${letter}1"]`)
      .boundingBox())!;
    expect(label.x + label.width).toBeLessThanOrEqual(seat.x + 1);
    // On the row's own line.
    expect(label.y).toBeLessThan(seat.y + seat.height);
    expect(label.y + label.height).toBeGreaterThan(seat.y);
    left ??= label.x;
    expect(label.x).toBeCloseTo(left, 0);
  }
}

test('each row’s letter leads its own row when the rows are uneven', async ({
  page,
}) => {
  await openSeating(page, room('Hall A', [3, 7, 2]));
  await expectLettersLeadRows(page, '[role="tabpanel"][aria-label="Hall A"]');
  await print(page, 'Hall A only');
  await expectLettersLeadRows(page, '.print-sheet');
});

test('two seats that share a number sit in one place, neither over the other', async ({
  page,
}) => {
  await openSeating(page, [
    seated('team_1', 'Hall A', 'A12L'),
    seated('team_2', 'Hall A', 'A12R'),
    seated('team_3', 'Hall A', 'A13'),
    seated('team_4', 'Hall A', 'B13'),
  ]);
  const seat = async (label: string) =>
    (await page
      .getByRole('dialog')
      .locator(`[data-seat="${label}"]`)
      .boundingBox())!;
  const [l, r, a13, b13] = [
    await seat('A12L'),
    await seat('A12R'),
    await seat('A13'),
    await seat('B13'),
  ];
  expect(l.x).toBeCloseTo(r.x, 0);
  expect(l.y + l.height).toBeLessThanOrEqual(r.y);
  expect(a13.x).toBeCloseTo(b13.x, 0);
  expect(r.x + r.width).toBeLessThanOrEqual(a13.x);
});

test('printing every room prints a room no team is seated in yet, and wraps a wide one', async ({
  page,
}) => {
  await openSeating(page, [
    ...room('Hall A', [26, 20]),
    seated('team_901', 'Hall B', null),
    seated('team_902', null, null),
  ]);
  await print(page, 'Every room, a page each');
  const sheet = page.locator('.print-sheet');
  await expect(sheet.getByRole('heading')).toHaveText(['Hall A', 'Hall B']);
  await expect(sheet).toContainText('team 901');
  // 26 columns are three blocks of 9, and each block names its rows.
  await expect(sheet.getByText('A', { exact: true })).toHaveCount(3);
  await expect(sheet.getByText('B', { exact: true })).toHaveCount(3);
  // Every seat is wide enough to read a name in on an A4 page.
  await page.setViewportSize({ width: 1047, height: 720 });
  const widths = await sheet
    .locator('[data-seat]')
    .evaluateAll((seats) => seats.map((s) => s.getBoundingClientRect().width));
  expect(widths).toHaveLength(46);
  expect(Math.min(...widths)).toBeGreaterThan(70);
});

test('a search counts its matches in every room and opens the first that has one', async ({
  page,
}) => {
  await openSeating(page, [
    ...room('Hall A', [3]),
    seated('team_801', 'Hall B', 'A01', { short_name: 'THU-1' }),
    seated('team_802', 'Hall B', null, { short_name: 'THU-2' }),
  ]);
  const dialog = page.getByRole('dialog');
  const tab = (name: string) => dialog.getByRole('tab', { name });
  await expect(tab('Hall A')).toHaveAttribute('aria-selected', 'true');
  await dialog.getByPlaceholder('Find a team or seat').fill('thu');
  await expect(tab('Hall B')).toHaveAttribute('aria-selected', 'true');
  await expect(tab('Hall A')).toHaveText('Hall A0/3');
  await expect(tab('Hall B')).toHaveText('Hall B2/2');
  await expect(dialog.locator('[data-seat="A01"]')).toHaveAttribute(
    'data-found',
    'true',
  );
  await expect(dialog.getByRole('button', { name: 'THU-2' })).toHaveAttribute(
    'data-found',
    'true',
  );
  // A room picked by hand stays, whatever it holds.
  await tab('Hall A').click();
  await expect(tab('Hall A')).toHaveAttribute('aria-selected', 'true');
});

test('a seat opens who sits there, by touch or from the keyboard', async ({
  page,
}) => {
  await openSeating(page, [
    seated('team_1', 'Hall A', 'A1', {
      machine: 'lab-a-01',
      organization: 'Tsinghua University',
      members: ['Ann', 'Bo'],
    }),
    seated('team_2', 'Hall A', 'A2'),
    seated('team_3', 'Hall A', null),
  ]);
  const dialog = page.getByRole('dialog').first();
  await dialog.getByRole('button', { name: /^A1/ }).focus();
  await page.keyboard.press('Enter');
  const details = page.getByRole('dialog', { name: 'Hall A · A1' });
  await expect(details).toContainText('team_1');
  await expect(details).toContainText('lab-a-01');
  await expect(details).toContainText('Tsinghua University');
  await expect(details).toContainText('Ann and Bo');
  await page.keyboard.press('Escape');
  await expect(details).toBeHidden();
  await dialog.getByRole('button', { name: 'team 3' }).click();
  await expect(page.getByRole('dialog', { name: 'Hall A' })).toContainText(
    'team_3',
  );
});
