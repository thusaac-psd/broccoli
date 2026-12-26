import { expect, test } from '@playwright/test';

import { mockApi, NOW, openFilters, pageOf, participant } from './api';

const people = Array.from({ length: 3 }, (_, i) => ({
  ...participant(100 + i, `team_${i}`),
  display_name: `Team ${i}`,
  registered_at: new Date(NOW - i * 60_000).toISOString(),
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
        before: { room: null, seat: null, machine: null },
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
      route.fulfill({
        json: {
          ...outcome(!body.dry_run),
          kept: [
            {
              user_id: people[1]!.user_id,
              username: people[1]!.username,
              display_name: people[1]!.display_name,
              reason: 'moved_since',
            },
          ],
        },
      });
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
  await expect(undo.getByText('Moved again since')).toBeVisible();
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
    return route.fulfill({ json: people[0] });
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

  // Only what was edited is sent, so a colleague's change to the rest stays.
  await dialog.getByRole('button', { name: 'Edit where team_0 sits' }).click();
  await expect(editor).toBeFocused();
  await page.getByLabel('Seat', { exact: true }).fill('');
  await page.keyboard.press('Enter');
  await expect(editor).toBeHidden();
  expect(saved).toEqual({ seat: null });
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
    return route.fulfill({ json: people[0] });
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

  // Only what was edited is sent, so another organizer's change to the rest
  // stands.
  await dialog
    .getByRole('button', { name: 'Edit the school and names of team_0' })
    .click();
  await page.getByRole('textbox', { name: 'Short name' }).fill('THU');
  await page.keyboard.press('Enter');
  await expect(school).toBeHidden();
  expect(saved).toEqual({ short_name: 'THU' });
});

/** What a batch changes, as the server answers it. */
const batchAnswer = (over: Record<string, unknown>) => ({
  applied: false,
  batch_id: null,
  changes: [],
  unchanged: [],
  kept: [],
  not_found: [],
  ...over,
});

const placed = (room: string | null, seat: string | null) => ({
  room,
  seat,
  machine: null,
});

test('removing one team from its row is previewed, keeps a team with work and can be undone', async ({
  page,
}) => {
  const sent: Record<string, unknown>[] = [];
  await page.route('**/api/v1/contests/1/participants/batch', (route) => {
    const body = route.request().postDataJSON();
    sent.push(body);
    const user = people.find((p) => p.user_id === body.targets.user_ids[0])!;
    const { user_id, username, display_name } = user;
    return route.fulfill({
      json: batchAnswer(
        username === 'team_0'
          ? {
              kept: [
                { user_id, username, display_name, reason: 'has_activity' },
              ],
            }
          : {
              applied: !body.dry_run,
              batch_id: body.dry_run ? null : 9,
              changes: [
                {
                  user_id,
                  username,
                  display_name,
                  before: placed(null, null),
                  after: null,
                },
              ],
            },
      ),
    });
  });
  await page.goto('/contests/1?manage=participants');
  const manage = page.getByRole('dialog').first();
  const remove = page.getByRole('dialog', { name: 'Remove from contest' });
  const row = (name: string) =>
    manage.getByRole('row').filter({ hasText: name });

  await row('team_0').getByRole('button', { name: 'Remove' }).click();
  await expect(
    remove.getByText('Has submitted, run code or had their time changed'),
  ).toBeVisible();
  await expect(
    remove.getByRole('button', { name: /^Remove \d/ }),
  ).toBeDisabled();
  await remove.getByRole('button', { name: 'Cancel' }).click();

  await row('team_1').getByRole('button', { name: 'Remove' }).click();
  await remove.getByRole('button', { name: 'Remove 1 contestant' }).click();
  await expect(remove).toBeHidden();
  expect(sent.at(-1)).toEqual({
    targets: { by: 'user_ids', user_ids: [101] },
    action: { kind: 'unenroll' },
    dry_run: false,
  });
  await expect(
    manage.getByRole('status').getByRole('button', { name: 'Undo' }),
  ).toBeVisible();
});

test('selecting every match takes the matches of the search shown, one read before included', async ({
  page,
}) => {
  const many = Array.from({ length: 30 }, (_, i) => ({
    ...participant(200 + i, i < 25 ? `red_${i}` : `blue_${i}`),
    registered_at: new Date(NOW).toISOString(),
  }));
  await page.route('**/api/v1/contests/1/participants/roster?**', (route) => {
    const url = new URL(route.request().url());
    const search = url.searchParams.get('search') ?? '';
    return route.fulfill({
      json: pageOf(
        many.filter((p) => p.username.includes(search)),
        url,
      ),
    });
  });
  let targets: { user_ids?: number[]; search?: string } = {};
  await page.route('**/api/v1/contests/1/participants/batch', (route) => {
    targets = route.request().postDataJSON().targets;
    return route.fulfill({ json: batchAnswer({}) });
  });
  await page.goto('/contests/1?manage=participants');
  const dialog = page.getByRole('dialog').first();
  const search = dialog.getByPlaceholder('Search enrolled contestants...');
  await expect(dialog.getByText('30 results')).toBeVisible();
  await search.fill('red');
  await expect(dialog.getByText('25 results')).toBeVisible();
  await search.fill('');
  await expect(dialog.getByText('30 results')).toBeVisible();
  await dialog.getByRole('button', { name: 'Next page' }).click();
  await expect(dialog.getByText('blue_29').first()).toBeVisible();
  // Read before: the answer comes from the cache.
  await search.fill('red');
  await expect(dialog.getByText('25 results')).toBeVisible();
  await dialog
    .getByRole('checkbox', { name: 'Select every row on this page' })
    .check();
  await dialog.getByRole('button', { name: 'Select all 25' }).click();
  await expect(dialog.getByText('25 selected')).toBeVisible();
  await dialog.getByRole('button', { name: 'Clear seats' }).click();
  await expect
    .poll(() => [...(targets.user_ids ?? [])].sort((a, b) => a - b))
    .toEqual(many.slice(0, 25).map((p) => p.user_id));
});

test('a move or a seat that lands on another team’s says so before it is made', async ({
  page,
}) => {
  const teams = [
    { ...people[0]!, room: 'Hall A', seat: 'A1' },
    { ...people[1]!, room: 'Hall B', seat: 'A01' },
    { ...people[2]!, room: 'Hall B', seat: 'A01' },
  ];
  await page.route('**/api/v1/contests/1/participants', (route) =>
    route.fulfill({ json: teams }),
  );
  await page.route('**/api/v1/contests/1/participants/roster?**', (route) =>
    route.fulfill({ json: pageOf(teams, new URL(route.request().url())) }),
  );
  await page.route('**/api/v1/contests/1/participants/batch', (route) => {
    const { user_id, username, display_name } = teams[0]!;
    return route.fulfill({
      json: batchAnswer({
        changes: [
          {
            user_id,
            username,
            display_name,
            before: placed('Hall A', 'A1'),
            after: placed('Hall B', 'A1'),
          },
        ],
      }),
    });
  });
  await page.goto('/contests/1?manage=participants');
  const manage = page.getByRole('dialog').first();
  await manage.getByRole('checkbox', { name: 'Select team_0' }).check();
  await manage.getByRole('button', { name: 'Move to room' }).click();
  const move = page.getByRole('dialog', { name: 'Move to room' });
  await move.getByLabel('Room').fill('Hall B');
  await move.getByRole('button', { name: 'Preview' }).click();
  await expect(move.getByRole('alert')).toContainText(/is given to .*team_0.*/);
  await move.getByRole('button', { name: 'Cancel' }).click();

  await manage.getByRole('button', { name: 'Edit where team_0 sits' }).click();
  const editor = page.getByRole('dialog', { name: 'Edit where team_0 sits' });
  await expect(editor.getByRole('alert')).toHaveCount(0);
  await editor.getByLabel('Room').fill('Hall B');
  await expect(editor.getByRole('alert')).toContainText('team_1');
  // The two teams already on one seat are not this edit's doing.
  await editor.getByLabel('Seat', { exact: true }).fill('A2');
  await expect(editor.getByRole('alert')).toHaveCount(0);
});

test('extra time for teams picked from a pasted list asks before it reopens an ended one', async ({
  page,
}) => {
  const time = (endedMinutesAgo: number) => ({
    start_offset_seconds: 0,
    extra_seconds: 0,
    paused_seconds: 0,
    window: {
      starts_at: new Date(NOW - 300 * 60_000).toISOString(),
      ends_at: new Date(NOW - endedMinutesAgo * 60_000).toISOString(),
      paused_since: null,
    },
  });
  await page.clock.install({ time: NOW });
  await page.route('**/api/v1/contests/1/participants/roster?**', (route) =>
    route.fulfill({
      json: pageOf(
        people.map((p, i) => ({ ...p, time: time(i === 1 ? 5 : -60) })),
        new URL(route.request().url()),
      ),
    }),
  );
  const sent: unknown[] = [];
  await page.route('**/api/v1/contests/1/participants/time', (route) => {
    sent.push(route.request().postDataJSON());
    return route.fulfill({ json: { changed: 2, participants: [] } });
  });
  await page.goto('/contests/1?manage=participants');
  const manage = page.getByRole('dialog').first();
  await manage.getByRole('button', { name: 'Select from list' }).click();
  const list = page.getByRole('dialog', { name: 'Select from list' });
  await list.getByLabel('Usernames').fill('team_1\nteam_2');
  await list.getByRole('button', { name: 'Select 2 contestants' }).click();
  await manage.getByRole('button', { name: 'Change time' }).click();
  const dialog = page.getByRole('dialog', { name: 'Change contest time' });
  await dialog.getByRole('button', { name: '+10 min' }).click();
  await dialog.getByRole('button', { name: 'Add', exact: true }).click();
  await expect(
    page.getByRole('dialog', {
      name: 'Reopen a contestant whose time ran out?',
    }),
  ).toBeVisible();
  expect(sent).toEqual([]);
});

test('an undo that puts a team back on a desk since given away says so', async ({
  page,
}) => {
  const teams = [
    { ...people[0]!, room: 'Hall A', seat: 'A1' },
    // A deleted account takes no desk.
    { ...people[1]!, room: 'Hall A', seat: 'A2', is_deleted: true },
  ];
  await page.route('**/api/v1/contests/1/participants', (route) =>
    route.fulfill({ json: teams }),
  );
  await page.route('**/api/v1/contests/1/participants/batches?**', (route) =>
    route.fulfill({
      json: pageOf(
        [
          {
            id: 7,
            action: { kind: 'unenroll' },
            changed: 2,
            actor_username: 'admin',
            undoes: null,
            undone_by: null,
            can_undo: true,
            created_at: new Date(NOW).toISOString(),
          },
        ],
        new URL(route.request().url()),
      ),
    }),
  );
  await page.route(
    '**/api/v1/contests/1/participants/batches/7/undo',
    (route) =>
      route.fulfill({
        json: batchAnswer({
          changes: ['A1', 'A2'].map((seat, i) => ({
            user_id: 900 + i,
            username: `back_${i}`,
            display_name: `Back ${i}`,
            before: null,
            after: placed('Hall A', seat),
          })),
        }),
      }),
  );
  await page.goto('/contests/1?manage=participants');
  const manage = page.getByRole('dialog').first();
  await manage.getByRole('tab', { name: 'Batch changes' }).click();
  await manage.getByRole('button', { name: 'Undo' }).click();
  const undo = page.getByRole('dialog', { name: 'Undo this batch change?' });
  await expect(undo.getByRole('alert')).toContainText(
    'Hall A · A1 is given to team_0 and back_0.',
  );
  await expect(undo.getByRole('alert')).not.toContainText('back_1');
});

test('a room edited while its preview loads applies only as previewed again', async ({
  page,
}) => {
  const sent: { room: string; dry: boolean }[] = [];
  let answer = () => {};
  const held = new Promise<void>((resolve) => (answer = resolve));
  await page.route('**/api/v1/contests/1/participants/batch', async (route) => {
    const body = route.request().postDataJSON();
    const { room } = body.action;
    sent.push({ room, dry: body.dry_run });
    if (room === 'Hall X') await held;
    const { user_id, username, display_name } = people[0]!;
    await route.fulfill({
      json: batchAnswer({
        applied: !body.dry_run,
        batch_id: body.dry_run ? null : 9,
        changes: [
          {
            user_id,
            username,
            display_name,
            before: placed('Hall B', 'B12'),
            after: placed(room, 'B12'),
          },
        ],
      }),
    });
  });
  await page.goto('/contests/1?manage=participants');
  const manage = page.getByRole('dialog').first();
  await manage.getByRole('checkbox', { name: 'Select team_0' }).check();
  await manage.getByRole('button', { name: 'Move to room' }).click();
  const move = page.getByRole('dialog', { name: 'Move to room' });
  await move.getByLabel('Room').fill('Hall X');
  await move.getByRole('button', { name: 'Preview' }).click();
  await expect.poll(() => sent.length).toBe(1);
  await move.getByLabel('Room').fill('Hall Y');
  await move.getByRole('button', { name: 'Preview' }).click();
  await expect(move.getByText('Hall Y · B12')).toBeVisible();
  // The answer for the room typed before comes last, and is not shown.
  const late = page.waitForResponse('**/participants/batch');
  answer();
  await late;
  await page.evaluate(() => new Promise(requestAnimationFrame));
  await expect(move.getByText('Hall Y · B12')).toBeVisible();
  await move.getByRole('button', { name: /^Apply/ }).click();
  await expect(move).toBeHidden();
  expect(sent).toEqual([
    { room: 'Hall X', dry: true },
    { room: 'Hall Y', dry: true },
    { room: 'Hall Y', dry: false },
  ]);
});
