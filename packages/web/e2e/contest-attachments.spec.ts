import { expect, test } from '@playwright/test';

import { mockApi } from './api';

// Files attached to the contest as a whole sit under its problems: a
// contestant downloads them, an organizer also uploads and deletes them.
test('a contestant downloads a contest attachment from the overview', async ({
  page,
}) => {
  const unanswered = await mockApi(page, 'contestant');
  await page.route(
    '**/api/v1/contests/1/attachments/01936f0e-1234-7abc-8000-0000000000c1',
    (route) =>
      route.fulfill({
        contentType: 'application/pdf',
        body: '%PDF-1.7',
      }),
  );
  await page.goto('/contests/1');

  await expect(
    page.getByRole('heading', { name: 'Attachments' }),
  ).toBeVisible();
  await expect(page.getByText('Drop files here')).toHaveCount(0);
  await expect(
    page.getByRole('button', { name: 'Delete statements.pdf' }),
  ).toHaveCount(0);

  const download = page.waitForEvent('download');
  await page.getByRole('button', { name: 'statements.pdf' }).click();
  expect((await download).suggestedFilename()).toBe('statements.pdf');
  expect(unanswered).toEqual([]);
});

test('an organizer manages contest attachments from the overview', async ({
  page,
}) => {
  const unanswered = await mockApi(page, 'admin');
  await page.goto('/contests/1');

  await expect(
    page.getByRole('heading', { name: 'Attachments' }),
  ).toBeVisible();
  await expect(
    page.getByRole('button', { name: 'Upload contest attachments' }),
  ).toBeVisible();
  await expect(
    page.getByRole('button', { name: 'Delete statements.pdf' }),
  ).toBeVisible();
  await expect(
    page.getByText('Contestants can download these once the contest starts.'),
  ).toBeVisible();
  expect(unanswered).toEqual([]);
});
