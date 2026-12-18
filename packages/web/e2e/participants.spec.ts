import { expect, test } from '@playwright/test';

import { mockApi, NOW, openFilters, pageOf } from './api';

const people = Array.from({ length: 3 }, (_, i) => ({
  user_id: 100 + i,
  username: `team_${i}`,
  display_name: `Team ${i}`,
  is_deleted: false,
  registered_at: new Date(NOW - i * 60_000).toISOString(),
  start_offset_seconds: 0,
  room: i === 0 ? 'Hall B' : null,
  seat: i === 0 ? 'B12' : null,
  organization: i === 0 ? 'Tsinghua University' : null,
  short_name: i === 0 ? 'THU-1' : null,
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

test('the list, the seating and the two logs are the views, and adding or importing opens from the list with a way back', async ({
  page,
}) => {
  await page.goto('/contests/1?manage=participants');
  const dialog = page.getByRole('dialog');
  await expect(
    dialog.getByRole('heading', { name: 'Manage contestants' }),
  ).toBeVisible();
  await expect(dialog.getByRole('tab')).toHaveText([
    'Contestants',
    'Seating',
    'Time log',
    'Batch changes',
  ]);
  await expect(dialog.getByText('team_0')).toBeVisible();

  await dialog.getByRole('button', { name: 'Import teams' }).click();
  await expect(
    dialog.getByRole('heading', { name: 'Import teams' }),
  ).toBeVisible();
  // An open action leaves the views behind.
  await expect(dialog.getByRole('tab')).toHaveCount(0);

  await dialog.getByRole('button', { name: 'Back to contestants' }).click();
  await expect(dialog.getByText('team_0')).toBeVisible();

  await dialog.getByRole('button', { name: 'Add existing accounts' }).click();
  await expect(
    dialog.getByRole('heading', { name: 'Add existing accounts' }),
  ).toBeVisible();
});

test('contestants picked from a pasted list are removed after a preview, and the list offers to undo it', async ({
  page,
}) => {
  const sent: { url: string; body: Record<string, unknown> }[] = [];
  const outcome = (applied: boolean) => ({
    applied,
    batch_id: applied ? 7 : null,
    changes: [
      {
        user_id: people[0]!.user_id,
        username: people[0]!.username,
        display_name: people[0]!.display_name,
        before: { room: null, seat: null },
        after: null,
      },
    ],
    unchanged: [],
    kept: [],
    not_found: [],
  });
  await page.route('**/api/v1/contests/1/participants/batch', (route) => {
    const body = route.request().postDataJSON();
    sent.push({ url: 'batch', body });
    route.fulfill({ json: outcome(!body.dry_run) });
  });
  await page.route(
    '**/api/v1/contests/1/participants/batches/7/undo',
    (route) => {
      const body = route.request().postDataJSON();
      sent.push({ url: 'undo', body });
      route.fulfill({ json: outcome(!body.dry_run) });
    },
  );
  await page.goto('/contests/1?manage=participants');
  const manage = page.getByRole('dialog');
  await manage.getByRole('button', { name: 'Select from list' }).click();
  const list = page.getByRole('dialog', { name: 'Select from list' });
  await list.getByLabel('Usernames').fill(`${people[0]!.username}\nghost`);
  await expect(list.getByText('1 of 2 found in this contest')).toBeVisible();
  await list.getByRole('button', { name: 'Select 1 contestant' }).click();

  await manage.getByRole('button', { name: 'Remove from contest' }).click();
  const remove = page.getByRole('dialog', { name: 'Remove from contest' });
  await expect(
    remove.getByRole('button', { name: 'Remove 1 contestant' }),
  ).toBeEnabled();
  expect(sent).toEqual([
    {
      url: 'batch',
      body: {
        targets: { by: 'user_ids', user_ids: [people[0]!.user_id] },
        action: { kind: 'unenroll' },
        dry_run: true,
      },
    },
  ]);
  await remove.getByRole('button', { name: 'Remove 1 contestant' }).click();
  await expect(remove).toBeHidden();
  expect(sent[1]?.body.dry_run).toBe(false);

  await manage
    .getByRole('status')
    .getByRole('button', { name: 'Undo' })
    .click();
  const undo = page.getByRole('dialog', { name: 'Undo this batch change?' });
  await undo.getByRole('button', { name: 'Undo for 1 contestant' }).click();
  await expect(undo).toBeHidden();
  await expect(manage.getByRole('status')).toBeHidden();
  expect(sent.slice(2).map((s) => [s.url, s.body.dry_run])).toEqual([
    ['undo', true],
    ['undo', false],
  ]);
});

test('a link to the seats opens the seating', async ({ page }) => {
  await page.goto('/contests/1?manage=seats');
  const dialog = page.getByRole('dialog');
  await expect(dialog.getByRole('tab', { name: 'Seating' })).toHaveAttribute(
    'data-state',
    'active',
  );
  await expect(dialog.getByRole('tab', { name: 'Hall B' })).toBeVisible();
});

test('switching views keeps the dialog one height, and editing a seat moves no column', async ({
  page,
}) => {
  let saved: unknown = null;
  await page.route('**/api/v1/contests/1/participants/*/seat', (route) => {
    saved = route.request().postDataJSON();
    return route.fulfill({ json: {} });
  });
  for (const log of ['time-log', 'batches'])
    await page.route(`**/api/v1/contests/1/participants/${log}?**`, (route) =>
      route.fulfill({ json: pageOf([], new URL(route.request().url())) }),
    );
  await page.goto('/contests/1?manage=participants');
  const dialog = page.getByRole('dialog');
  await expect(dialog.getByText('team_0')).toBeVisible();

  const height = async () => (await dialog.boundingBox())!.height;
  const columns = () =>
    dialog
      .locator('thead th')
      .evaluateAll((cells) =>
        cells.map((cell) => Math.round(cell.getBoundingClientRect().width)),
      );
  await expect.poll(height).toBeGreaterThan(0);
  const first = await height();
  for (const tab of ['Seating', 'Time log', 'Batch changes', 'Contestants']) {
    await dialog.getByRole('tab', { name: tab }).click();
    await expect(dialog.getByRole('tab', { name: tab })).toHaveAttribute(
      'data-state',
      'active',
    );
    expect(await height()).toBe(first);
  }

  const before = await columns();
  await dialog.getByRole('button', { name: 'Edit where team_1 sits' }).click();
  const editor = page.getByRole('dialog').getByLabel('Room');
  await expect(editor).toBeFocused();
  expect(await columns()).toEqual(before);
  await editor.fill('Hall C');
  await page.getByLabel('Seat', { exact: true }).fill('C3');
  await page.getByLabel('Machine hostname').fill('lab-c-03');
  await page.keyboard.press('Enter');
  await expect(editor).toBeHidden();
  expect(saved).toEqual({ room: 'Hall C', seat: 'C3', machine: 'lab-c-03' });
  expect(await columns()).toEqual(before);
});

test('the list narrows to one room, or to the teams with no room', async ({
  page,
}) => {
  const asked: (string | null)[] = [];
  await page.route('**/api/v1/contests/1/participants/roster?**', (route) => {
    const url = new URL(route.request().url());
    const room = url.searchParams.get('room');
    asked.push(room);
    return route.fulfill({
      json: pageOf(
        people.filter((p) => room === null || (p.room ?? '') === room),
        url,
      ),
    });
  });
  await page.goto('/contests/1?manage=participants');
  const dialog = page.getByRole('dialog');
  await expect(dialog.getByText('team_1')).toBeVisible();

  await openFilters(page);
  await dialog.getByRole('button', { name: 'Any room' }).click();
  await page.getByRole('menuitem', { name: 'Hall B' }).click();
  await expect(dialog.getByText('team_1')).toBeHidden();
  await expect(dialog.getByText('team_0')).toBeVisible();
  expect(asked.at(-1)).toBe('Hall B');

  await dialog.getByRole('button', { name: 'Hall B' }).click();
  await page.getByRole('menuitem', { name: 'No room' }).click();
  await expect(dialog.getByText('team_1')).toBeVisible();
  await expect(dialog.getByText('team_0')).toBeHidden();
  expect(asked.at(-1)).toBe('');
});

test('a team’s school, short name and pronunciation are edited from the list', async ({
  page,
}) => {
  let saved: unknown = null;
  await page.route('**/api/v1/contests/1/participants/*/profile', (route) => {
    saved = route.request().postDataJSON();
    return route.fulfill({ json: {} });
  });
  await page.setViewportSize({ width: 1440, height: 900 });
  await page.goto('/contests/1?manage=participants');
  const dialog = page.getByRole('dialog');
  await expect(dialog.getByText('Tsinghua University (THU-1)')).toBeVisible();
  // The school sits under the name, so the roster fits a laptop's width.
  expect(
    await dialog.evaluate((root) =>
      [root, ...Array.from(root.querySelectorAll('*'))].some(
        (el) =>
          el.scrollWidth > el.clientWidth + 1 &&
          ['auto', 'scroll'].includes(getComputedStyle(el).overflowX),
      ),
    ),
  ).toBe(false);
  // Every header fits its column.
  expect(
    await dialog
      .locator('thead th')
      .evaluateAll((cells) =>
        cells
          .filter((cell) => cell.scrollWidth > cell.clientWidth + 1)
          .map((cell) => cell.textContent),
      ),
  ).toEqual([]);
  // A typical school name shows whole.
  await expect(
    dialog.getByText('Tsinghua University (THU-1)'),
  ).toHaveJSProperty(
    'scrollWidth',
    await dialog
      .getByText('Tsinghua University (THU-1)')
      .evaluate((el) => el.clientWidth),
  );

  await dialog
    .getByRole('button', { name: 'Edit the school and names of team_1' })
    .click();
  const school = page.getByRole('textbox', { name: 'School' });
  await expect(school).toBeFocused();
  await school.fill('Peking University');
  await page.getByRole('textbox', { name: 'Short name' }).fill('PKU');
  await page.getByRole('textbox', { name: 'Pronunciation' }).fill('bay-jing');
  await page.keyboard.press('Enter');
  await expect(school).toBeHidden();
  expect(saved).toEqual({
    organization: 'Peking University',
    short_name: 'PKU',
    pronunciation: 'bay-jing',
  });
});
