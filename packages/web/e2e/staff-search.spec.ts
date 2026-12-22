import { expect, type Page, test } from '@playwright/test';

import { mockApi } from './api';

// The staff search: what it lists, where a pick leads, and that the keyboard
// alone reaches it.

const seated = (user_id: number, username: string, seat: string) => ({
  user_id,
  username,
  display_name: username,
  room: 'Lab 1',
  seat,
});

async function mockSearch(page: Page) {
  await mockApi(page, 'admin');
  const asked: URLSearchParams[] = [];
  await page.route('**/participants/roster?**', async (route) => {
    const params = new URL(route.request().url()).searchParams;
    asked.push(params);
    const data = params.get('search')?.toLowerCase().startsWith('a7')
      ? [seated(21, 'team21', 'A7'), seated(35, 'team35', 'A71')]
      : [];
    await route.fulfill({
      json: {
        data,
        pagination: { page: 1, per_page: 6, total: 2, total_pages: 1 },
      },
    });
  });
  await page.route('**/users/lookup?**', (route) =>
    route.fulfill({ json: [] }),
  );
  return asked;
}

const input = (page: Page) =>
  page.getByRole('combobox', { name: /^Team, seat/ });
const options = (page: Page) => page.getByRole('option');

async function openWithKeys(page: Page) {
  await page.goto('/contests/1');
  await expect(page.getByRole('button', { name: 'Search' })).toBeVisible();
  await page.keyboard.press('Control+k');
}

test('a seat typed and entered at once opens its team', async ({ page }) => {
  const asked = await mockSearch(page);
  await openWithKeys(page);
  await input(page).fill('A7');
  await page.keyboard.press('Enter');
  await expect(page).toHaveURL(/\/contests\/1\/submissions\?user=21$/);
  await expect(page.getByRole('dialog')).toBeHidden();
  expect(asked.at(-1)?.get('sort_by')).toBe('match');
});

test('before anything is typed it lists the pages the sidebar has', async ({
  page,
}) => {
  await mockSearch(page);
  await page.goto('/contests/1');
  await page.getByRole('button', { name: 'Search' }).click();
  const pages = page.getByRole('group', { name: 'Spring Training Contest' });
  await expect(
    pages.getByRole('option', { name: 'Contest report' }),
  ).toBeVisible();
  await expect(
    page
      .getByRole('group', { name: 'Pages', exact: true })
      .getByRole('option', { name: 'Dashboard' }),
  ).toBeVisible();

  await input(page).fill('contest rep');
  await expect(options(page)).toHaveCount(1);
  await page.keyboard.press('Enter');
  await expect(page).toHaveURL(/\/contests\/1\/report$/);
});

test('arrows move the pick, and a problem is found by its label', async ({
  page,
}) => {
  await mockSearch(page);
  await openWithKeys(page);
  await input(page).fill('a7');
  const teams = page.getByRole('group', { name: 'Contestants' });
  await expect(teams.getByRole('option')).toHaveText([
    'team21Lab 1 A7',
    'team35Lab 1 A71',
  ]);
  await page.keyboard.press('ArrowDown');
  await expect(teams.getByRole('option').nth(1)).toHaveAttribute(
    'aria-selected',
    'true',
  );

  await input(page).fill('B');
  await page
    .getByRole('group', { name: 'Contest problems' })
    .getByRole('option', { name: /^B\. / })
    .click();
  await expect(page).toHaveURL(/\/contests\/1\/problems\/\d+$/);
});

test('an open dialog keeps the keys to itself', async ({ page }) => {
  await mockSearch(page);
  await page.goto('/contests/1');
  await page.getByRole('button', { name: 'Copy contest' }).click();
  await page.getByRole('dialog').getByLabel('Title').fill('Typed');
  await page.keyboard.press('Control+k');
  await expect(input(page)).toHaveCount(0);
  await expect(page.getByRole('dialog').getByLabel('Title')).toHaveValue(
    'Typed',
  );
});

test('a contestant has no such search', async ({ page }) => {
  await mockApi(page, 'contestant');
  await page.goto('/contests/1');
  await expect(page.getByRole('link', { name: 'Submissions' })).toBeVisible();
  await expect(page.getByRole('button', { name: 'Search' })).toHaveCount(0);
  await page.keyboard.press('Control+k');
  await expect(page.getByRole('dialog')).toHaveCount(0);
});
