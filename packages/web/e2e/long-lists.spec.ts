import { expect, test } from '@playwright/test';

import { mockApi, SYSTEM_OVERVIEW } from './api';

// Every list that grows with the size of a venue stays bounded: a page of it
// at a time, or its first items with a way to see the rest.

const worker = SYSTEM_OVERVIEW.workers[0];
const workers = Array.from({ length: 40 }, (_, i) => ({
  ...worker,
  id: `lab-pc-${String(i + 1).padStart(2, '0')}`,
  hostname: `lab-pc-${String(i + 1).padStart(2, '0')}`,
  missing_platform_tools: [],
  accepting_work: true,
}));

test('the system page shows a large fleet a page at a time', async ({
  page,
}) => {
  await mockApi(page, 'admin');
  await page.route('**/api/v1/admin/system/overview', (route) =>
    route.fulfill({
      json: {
        ...SYSTEM_OVERVIEW,
        workers,
        incompatible_workers: Array.from({ length: 30 }, (_, i) => ({
          id: `old-${i + 1}`,
          version: '0.0.1',
        })),
      },
    }),
  );
  await page.goto('/admin/system');

  await expect(
    page.getByText('lab-pc-01', { exact: true }).first(),
  ).toBeVisible();
  await expect(page.getByText('lab-pc-13', { exact: true })).toHaveCount(0);
  const pager = page.getByRole('navigation', { name: 'Pagination' });
  await expect(pager).toContainText('1–12 of 40');
  await pager.getByRole('button', { name: 'Next' }).click();
  await expect(
    page.getByText('lab-pc-13', { exact: true }).first(),
  ).toBeVisible();

  const alert = page.getByRole('alert').filter({ hasText: 'old-1:' });
  await expect(alert.getByRole('listitem')).toHaveCount(5);
  await alert.getByRole('button', { name: 'Show 25 more' }).click();
  await expect(alert.getByRole('listitem')).toHaveCount(30);
  await alert.getByRole('button', { name: 'Show fewer' }).click();
  await expect(alert.getByRole('listitem')).toHaveCount(5);
});
