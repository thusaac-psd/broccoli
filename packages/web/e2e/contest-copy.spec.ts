import { expect, type Page, test } from '@playwright/test';

import { mockApi } from './api';

// Copying a contest: what is sent, where it lands, and what it says is left
// to set.

async function answerCopy(
  page: Page,
  left: { secrets_unset: string[]; settings_left_out: string[] },
) {
  const sent: { title: string; start_time: string }[] = [];
  await page.route('**/api/v1/contests/1/copy', async (route) => {
    const body = route.request().postDataJSON();
    sent.push(body);
    const contest = await page.evaluate(() =>
      fetch('/api/v1/contests/1').then((r) => r.json()),
    );
    await route.fulfill({
      status: 201,
      json: { contest: { ...contest, id: 2, title: body.title }, ...left },
    });
  });
  return sent;
}

const dialog = (page: Page) => page.getByRole('dialog');

async function openCopy(page: Page) {
  await page.goto('/contests/1');
  await page.getByRole('button', { name: 'Copy contest' }).click();
}

test('a copy is sent with its title and start, then opened', async ({
  page,
}) => {
  await mockApi(page, 'admin');
  const sent = await answerCopy(page, {
    secrets_unset: [],
    settings_left_out: [],
  });
  await openCopy(page);
  await expect(dialog(page).getByText(/^Ends /)).toBeVisible();
  await dialog(page).getByLabel('Title').fill('Second round');
  await dialog(page).getByRole('button', { name: 'Copy contest' }).click();

  await expect(page).toHaveURL(/\/contests\/2$/);
  await expect(dialog(page)).toBeHidden();
  expect(sent).toHaveLength(1);
  expect(sent[0].title).toBe('Second round');
  expect(new Date(sent[0].start_time).getTime()).not.toBeNaN();
});

test('plugins whose settings need a hand are named first', async ({ page }) => {
  await mockApi(page, 'admin');
  await answerCopy(page, {
    secrets_unset: ['some-plugin'],
    settings_left_out: ['gone-plugin'],
  });
  await openCopy(page);
  await dialog(page).getByRole('button', { name: 'Copy contest' }).click();

  await expect(dialog(page).getByRole('listitem')).toHaveText([
    'Set passwords and tokens again for some-plugin. They are never copied.',
    /^The settings of gone-plugin were not copied/,
  ]);
  await dialog(page).getByRole('button', { name: 'Open contest' }).click();
  await expect(page).toHaveURL(/\/contests\/2$/);
});

test('a refused copy keeps what was typed', async ({ page }) => {
  await mockApi(page, 'admin');
  await page.route('**/api/v1/contests/1/copy', (route) =>
    route.fulfill({
      status: 400,
      json: { code: 'VALIDATION_ERROR', message: 'no' },
    }),
  );
  await openCopy(page);
  await dialog(page).getByLabel('Title').fill('Second round');
  await dialog(page).getByRole('button', { name: 'Copy contest' }).click();
  await expect(page.locator('[data-sonner-toast]')).toBeVisible();
  await expect(dialog(page).getByLabel('Title')).toHaveValue('Second round');
});
