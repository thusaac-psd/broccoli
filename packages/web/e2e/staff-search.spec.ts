import { expect, type Page, test } from '@playwright/test';

import { mockApi, openStaffSearch } from './api';

// The staff search: what it lists, where a pick leads, and that the keyboard
// alone reaches it.

const input = (page: Page) =>
  page.getByRole('combobox', { name: /^Team, seat/ });
const options = (page: Page) => page.getByRole('option');

async function openWithKeys(page: Page) {
  await page.goto('/contests/1');
  // Staff read this once the page knows who they are, on a phone too.
  await expect(
    page.getByRole('button', { name: 'Copy contest' }),
  ).toBeVisible();
  await page.keyboard.press('Control+k');
}

test('a seat typed and entered at once opens its team', async ({ page }) => {
  await mockApi(page, 'admin');
  await openWithKeys(page);
  await input(page).fill('A7');
  await page.keyboard.press('Enter');
  await expect(page).toHaveURL(/\/contests\/1\/submissions\?user=21$/);
  await expect(page.getByRole('dialog')).toBeHidden();
});

test('before anything is typed it lists the pages the sidebar has', async ({
  page,
}) => {
  await mockApi(page, 'admin');
  await page.goto('/contests/1');
  await openStaffSearch(page);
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
  await mockApi(page, 'admin');
  await openWithKeys(page);
  await input(page).fill('a7');
  const teams = page.getByRole('group', { name: 'Contestants' });
  await expect(teams.getByRole('option')).toHaveText([
    'Binary Beans (team21)Lab 1 A7',
    'Segment Trees (team35)Lab 1 A71',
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

test('names are found by pinyin, a typo, a member or a machine', async ({
  page,
}) => {
  await mockApi(page, 'admin');
  await openWithKeys(page);
  for (const [text, found] of [
    ['qinghua', '清华大学一队 (team40)Lab 1 B2'],
    ['qhdx', '清华大学一队 (team40)Lab 1 B2'],
    ['wangxm', '清华大学一队 (team40)王小明 · Lab 1 B2'],
    ['bianry baens', 'Binary Beans (team21)Lab 1 A7'],
    ['pc-102', 'Segment Trees (team35)pc-102 · Lab 1 A71'],
    ['lab1b2', '清华大学一队 (team40)Lab 1 B2'],
  ]) {
    await input(page).fill(text);
    await expect(options(page).first(), text).toHaveText(found);
  }
});

test('a problem of another contest is found by its label and contest', async ({
  page,
}) => {
  await mockApi(page, 'admin');
  await openWithKeys(page);
  await input(page).fill('upcoming b');
  await expect(options(page).first()).toHaveText('B. MatrixUpcoming Qualifier');
  await page.keyboard.press('Enter');
  await expect(page).toHaveURL(/\/contests\/2\/problems\/3$/);
});

test('questions, submissions and contest actions are found too', async ({
  page,
}) => {
  await mockApi(page, 'admin');
  await page.route('**/api/v1/contests/1/clarifications', (route) =>
    route.fulfill({
      json: {
        data: [
          {
            id: 9,
            contest_id: 1,
            author_id: 2,
            author_name: 'alice',
            content: 'Is the graph connected?',
            clarification_type: 'question',
            recipient_id: null,
            recipient_name: null,
            is_public: false,
            resolved: false,
            problem_id: null,
            created_at: '2026-06-01T09:10:00Z',
            updated_at: '2026-06-01T09:10:00Z',
            replies: [],
          },
        ],
      },
    }),
  );
  await openWithKeys(page);
  await input(page).fill('connected');
  await expect(options(page)).toHaveText(['Is the graph connected?alice']);

  await input(page).fill('#1234');
  await expect(options(page)).toHaveText(['Open submission #1234']);

  await input(page).fill('seat plan');
  await page.keyboard.press('Enter');
  await expect(
    page.getByRole('dialog', { name: 'Manage contestants' }),
  ).toBeVisible();
  await expect(page).toHaveURL(/\/contests\/1$/);
});

test('an open dialog keeps the keys to itself', async ({ page }) => {
  await mockApi(page, 'admin');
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
  await expect(
    page.getByRole('main').getByText('Sum of Two Integers'),
  ).toBeVisible();
  await expect(page.getByRole('button', { name: 'Search' })).toHaveCount(0);
  await page.keyboard.press('Control+k');
  await expect(page.getByRole('dialog')).toHaveCount(0);
});
