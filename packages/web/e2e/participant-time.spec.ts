import { expect, type Page, test } from '@playwright/test';

import { contest, mockApi, NOW, pageOf } from './api';

const at = (offsetMinutes: number) =>
  new Date(NOW + offsetMinutes * 60_000).toISOString();

const window = (endsAt: number, pausedSince: number | null = null) => ({
  starts_at: at(-60),
  ends_at: at(endsAt),
  paused_since: pausedSince === null ? null : at(pausedSince),
});

/** Three contestants: one on the contest's time, one with extra time, one paused alone. */
const ROSTER = [
  {
    user_id: 2,
    username: 'alice',
    display_name: 'Alice',
    is_deleted: false,
    registered_at: at(-24 * 60),
    time: {
      start_offset_seconds: 0,
      extra_seconds: 0,
      paused_seconds: 0,
      window: window(240),
    },
  },
  {
    user_id: 3,
    username: 'bob',
    display_name: 'Bob',
    is_deleted: false,
    registered_at: at(-24 * 60),
    time: {
      start_offset_seconds: 0,
      extra_seconds: 15 * 60,
      paused_seconds: 0,
      window: window(255),
    },
  },
  {
    user_id: 4,
    username: 'carol',
    display_name: 'Carol',
    is_deleted: false,
    registered_at: at(-24 * 60),
    time: {
      start_offset_seconds: 30 * 60,
      extra_seconds: 0,
      paused_seconds: 0,
      window: { ...window(270, -5), starts_at: at(-30) },
    },
  },
];

const LOG = [
  {
    id: 1,
    user_id: 3,
    username: 'bob',
    display_name: 'Bob',
    kind: 'extra_time',
    before_seconds: 0,
    after_seconds: 15 * 60,
    reason: 'Machine restarted',
    actor_username: 'admin',
    created_at: at(-20),
  },
];

/** Opens the running contest's participants as an organizer. */
async function openParticipants(page: Page) {
  await page.goto('/contests');
  await page
    .getByRole('row', { name: /Running/ })
    .getByRole('button', { name: 'Actions' })
    .click();
  await page.getByRole('menuitem', { name: 'Manage Participants' }).click();
}

async function mockRoster(page: Page, roster = ROSTER) {
  await page.route(/\/api\/v1\/contests\/\d+\/participants$/, (route) =>
    route.fulfill({ json: roster }),
  );
  await page.route(
    /\/api\/v1\/contests\/\d+\/participants\/roster(\?.*)?$/,
    (route) =>
      route.fulfill({ json: pageOf(roster, new URL(route.request().url())) }),
  );
  await page.route(
    /\/api\/v1\/contests\/\d+\/participants\/time-log(\?.*)?$/,
    (route) =>
      route.fulfill({ json: pageOf(LOG, new URL(route.request().url())) }),
  );
}

// An organizer gives two contestants ten more minutes in one change, with a
// reason, and reads it in the contest's time log.
test('extra time goes to every selected contestant at once', async ({
  page,
}) => {
  await page.clock.install({ time: NOW });
  await mockApi(page, 'admin');
  await mockRoster(page);
  const sent: unknown[] = [];
  await page.route(/\/api\/v1\/contests\/\d+\/participants\/time$/, (route) => {
    sent.push(route.request().postDataJSON());
    return route.fulfill({ json: { changed: 2, participants: [] } });
  });

  await openParticipants(page);
  await expect(
    page.getByRole('button', { name: "Change bob's time" }),
  ).toHaveText('+15 min');
  await expect(
    page.getByRole('button', { name: "Change carol's time" }),
  ).toContainText('Paused');
  await page.getByRole('checkbox', { name: /alice/ }).check();
  await page.getByRole('checkbox', { name: /bob/ }).check();
  await page.getByRole('button', { name: 'Change time' }).click();
  const dialog = page.getByRole('dialog', { name: 'Change contest time' });
  await expect(dialog.getByText('2 contestants')).toBeVisible();
  await dialog.getByRole('button', { name: '+10 min' }).click();
  await dialog.getByLabel('Reason').fill('Power cut in lab B');
  await dialog.getByRole('button', { name: 'Add', exact: true }).click();

  await expect(page.getByText("Changed 2 contestants' time.")).toBeVisible();
  expect(sent).toEqual([
    {
      user_ids: [2, 3],
      change: { action: 'add_extra_time', seconds: 600 },
      reason: 'Power cut in lab B',
    },
  ]);

  await page.getByRole('tab', { name: 'Time log' }).click();
  await expect(
    page.getByRole('cell', { name: 'Extra time 0 → 15 min' }),
  ).toBeVisible();
  await expect(
    page.getByRole('cell', { name: 'Machine restarted' }),
  ).toBeVisible();
});

// A contestant paused alone opens on Resume, with their own time above it.
test('a paused contestant opens on resume with their time shown', async ({
  page,
}) => {
  await page.clock.install({ time: NOW });
  await mockApi(page, 'admin');
  await mockRoster(page);
  const sent: unknown[] = [];
  await page.route(/\/api\/v1\/contests\/\d+\/participants\/time$/, (route) => {
    sent.push(route.request().postDataJSON());
    return route.fulfill({ json: { changed: 1, participants: [] } });
  });

  await openParticipants(page);
  await page.getByRole('button', { name: "Change carol's time" }).click();
  const dialog = page.getByRole('dialog', { name: 'Change contest time' });
  await expect(dialog.getByText('Paused since')).toBeVisible();
  await expect(dialog.getByText('30 min').first()).toBeVisible();
  await dialog.getByRole('button', { name: 'Resume', exact: true }).click();
  await expect
    .poll(() => sent)
    .toEqual([{ user_ids: [4], change: { action: 'resume' }, reason: '' }]);
});

const timedApart = (heldSince: string | null) => ({
  ...contest(1, 'Spring Training Contest 2026', -60, 240, 'running'),
  timeline: {
    ends_at: at(240),
    paused_since: null,
    closes_at: at(300),
    held_since: heldSince,
  },
});

// A contestant who starts an hour late opens a problem early: the page
// counts down to their own start instead of reading the problem as missing.
test('a late starter sees their own start on a problem before it', async ({
  page,
}) => {
  await page.clock.install({ time: NOW });
  await mockApi(page, 'contestant');
  await page.route(/\/api\/v1\/contests\/1$/, (route) =>
    route.fulfill({ json: timedApart(null) }),
  );
  await page.route(/\/api\/v1\/contests\/1\/me$/, (route) =>
    route.fulfill({
      json: {
        contest_id: 1,
        user_id: 2,
        is_registered: true,
        registered_at: at(-24 * 60),
        start_offset_seconds: 120 * 60,
        extra_seconds: 0,
        window: { starts_at: at(60), ends_at: at(360), paused_since: null },
      },
    }),
  );
  let problemReads = 0;
  await page.route(/\/api\/v1\/contests\/1\/problems\/\d+$/, (route) => {
    problemReads += 1;
    return route.fulfill({
      status: 404,
      json: { code: 'NOT_FOUND', message: '' },
    });
  });

  await page.goto('/contests/1/problems/1');
  await expect(page.getByText('Your contest time starts at')).toBeVisible();
  expect(problemReads).toBe(0);
});

// A contestant paused alone holds the contest open: every page of it tells
// its organizers, so a pause left on by mistake is seen.
test('organizers see that a paused contestant holds the contest open', async ({
  page,
}) => {
  await page.clock.install({ time: NOW });
  await mockApi(page, 'admin');
  await page.route(/\/api\/v1\/contests\/1$/, (route) =>
    route.fulfill({ json: timedApart(at(-10)) }),
  );
  await page.goto('/contests/1');
  await expect(
    page.getByText(
      'A contestant is paused. The contest stays open until they are resumed.',
    ),
  ).toBeVisible();
});

// Extra time for a contestant whose time already ran out lets them submit
// again, so the organizer confirms it before it is sent.
test('extra time that reopens an ended contestant asks first', async ({
  page,
}) => {
  await page.clock.install({ time: NOW });
  await mockApi(page, 'admin');
  const ended = {
    ...ROSTER[0],
    time: { ...ROSTER[0].time, window: window(-5) },
  };
  await mockRoster(page, [ended, ...ROSTER.slice(1)]);
  const sent: unknown[] = [];
  await page.route(/\/api\/v1\/contests\/\d+\/participants\/time$/, (route) => {
    sent.push(route.request().postDataJSON());
    return route.fulfill({ json: { changed: 1, participants: [] } });
  });

  await openParticipants(page);
  await page.getByRole('button', { name: "Change alice's time" }).click();
  const dialog = page.getByRole('dialog', { name: 'Change contest time' });
  await dialog.getByRole('button', { name: '+10 min' }).click();
  await dialog.getByRole('button', { name: 'Add', exact: true }).click();
  const confirm = page.getByRole('dialog', {
    name: 'Reopen a contestant whose time ran out?',
  });
  await expect(confirm).toBeVisible();
  expect(sent).toEqual([]);
  await confirm.getByRole('button', { name: 'Reopen' }).click();

  await expect(page.getByText("Changed 1 contestant's time.")).toBeVisible();
  expect(sent).toEqual([
    {
      user_ids: [2],
      change: { action: 'add_extra_time', seconds: 600 },
      reason: '',
    },
  ]);
});
