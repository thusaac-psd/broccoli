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

test('the participant list is the one view, and adding or seating opens from it with a way back', async ({
  page,
}) => {
  await page.goto('/contests/1?manage=participants');
  const dialog = page.getByRole('dialog');
  await expect(
    dialog.getByRole('heading', { name: 'Manage participants' }),
  ).toBeVisible();
  await expect(dialog.getByRole('tab')).toHaveCount(0);
  await expect(dialog.getByText('team_0')).toBeVisible();

  await dialog.getByRole('button', { name: 'Add participants' }).click();
  const items = page.getByRole('menuitem');
  await expect(items).toHaveCount(3);
  await items.filter({ hasText: 'Enroll from a CSV roster' }).click();
  await expect(
    dialog.getByRole('heading', { name: 'Enroll from a CSV roster' }),
  ).toBeVisible();

  await dialog.getByRole('button', { name: 'Back to participants' }).click();
  await expect(dialog.getByText('team_0')).toBeVisible();

  await dialog.getByRole('button', { name: 'Import seat plan' }).click();
  await expect(
    dialog.getByRole('heading', { name: 'Import seat plan' }),
  ).toBeVisible();
});

test('a link to the seats opens the seat plan import', async ({ page }) => {
  await page.goto('/contests/1?manage=seats');
  await expect(
    page.getByRole('dialog').getByRole('heading', { name: 'Import seat plan' }),
  ).toBeVisible();
});
