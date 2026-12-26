import { expect, type Page, test } from '@playwright/test';

import { mockApi, NOW, pageOf, participant } from './api';

/** The built-in staff roles, with what each is given when it is seeded. */
const STAFF = {
  judge: [
    'contest:assist',
    'contest:manage',
    'submission:rejudge',
    'submission:view_all',
  ],
  problem_setter: [
    'problem:create',
    'problem:edit',
    'submission:submit',
    'submission:view_all',
  ],
};

const HOLD = {
  id: 5,
  problem_id: 1,
  problem_title: 'Sum',
  reason: 'test 14 is wrong',
  held_by: 'chief',
  held_at: new Date(NOW - 60_000).toISOString(),
  waiting: 3,
};

async function signInAs(page: Page, role: keyof typeof STAFF) {
  await mockApi(page, 'admin');
  await page.route('**/api/v1/auth/refresh', (route) =>
    route.fulfill({
      json: {
        token: 'e2e',
        expires_in: 300,
        id: 1,
        username: role,
        display_name: role,
        roles: [role],
        permissions: STAFF[role],
      },
    }),
  );
}

/** Answers the judge's own alerts with the holds `holds` gives. */
const mockAlerts = (page: Page, holds: unknown[]) =>
  page.route('**/api/v1/alerts', (route) =>
    route.fulfill({ json: { alerts: [], holds } }),
  );

test('a judge is offered no contest to create or delete, and a problem setter no problem to delete', async ({
  page,
}) => {
  await signInAs(page, 'judge');
  await mockAlerts(page, []);
  await page.goto('/contests');
  await expect(page.getByRole('table').first()).toBeVisible();
  await expect(
    page.getByRole('button', { name: 'Create contest' }),
  ).toHaveCount(0);
  await expect(page.getByRole('checkbox')).toHaveCount(0);

  await signInAs(page, 'problem_setter');
  await page.goto('/problems');
  await expect(page.getByRole('table').first()).toBeVisible();
  await expect(
    page.getByRole('button', { name: 'Create problem' }).first(),
  ).toBeVisible();
  await expect(page.getByRole('checkbox')).toHaveCount(0);
});

test('a judge holds one problem from the running contest, and sees and releases a hold without the operations page', async ({
  page,
}) => {
  await signInAs(page, 'judge');
  await mockAlerts(page, [HOLD]);
  const placed: unknown[] = [];
  await page.route('**/api/v1/admin/system/holds', (route) => {
    placed.push(route.request().postDataJSON());
    return route.fulfill({ json: { ...HOLD, id: 6, problem_id: 2 } });
  });
  await page.goto('/contests/1');

  const banner = page.getByRole('region', { name: 'Judging held' });
  await expect(banner).toContainText('test 14 is wrong');
  await expect(banner.getByRole('button', { name: /^Release/ })).toBeVisible();
  await expect(banner.getByRole('link')).toHaveCount(0);

  await page.getByRole('button', { name: 'Hold judging' }).click();
  const dialog = page.getByRole('dialog', { name: 'Hold judging' });
  // The contest it was opened from is already chosen.
  await dialog.getByRole('button', { name: 'Problem', exact: true }).click();
  await page.getByRole('option', { name: /B$/ }).click();
  await dialog.getByLabel('Reason').fill('checker rejects valid output');
  await dialog.getByRole('button', { name: 'Hold judging' }).click();
  await expect(dialog).toBeHidden();
  expect(placed).toEqual([
    { problem_id: 2, reason: 'checker rejects valid output' },
  ]);
});

test('a judge disqualifies a contestant from the roster', async ({ page }) => {
  await signInAs(page, 'judge');
  await mockAlerts(page, []);
  const people = [
    {
      ...participant(100, 'team_0'),
      registered_at: new Date(NOW).toISOString(),
    },
  ];
  await page.route('**/api/v1/contests/1/participants', (route) =>
    route.fulfill({ json: people }),
  );
  await page.route('**/api/v1/contests/1/participants/roster?**', (route) =>
    route.fulfill({ json: pageOf(people, new URL(route.request().url())) }),
  );
  const sent: unknown[] = [];
  await page.route(
    '**/api/v1/contests/1/participants/disqualification',
    (route) => {
      sent.push(route.request().postDataJSON());
      return route.fulfill({ json: { changed: 1, participants: [] } });
    },
  );
  await page.goto('/contests/1?manage=participants');
  await page.getByRole('button', { name: 'Disqualify' }).click();
  const ask = page.getByRole('dialog', { name: /^Disqualify / });
  await ask.getByLabel('Reason').fill('Copied code');
  await ask.getByRole('button', { name: 'Disqualify' }).click();
  await expect(ask).toBeHidden();
  expect(sent).toEqual([
    { user_ids: [100], disqualified: true, reason: 'Copied code' },
  ]);
});
