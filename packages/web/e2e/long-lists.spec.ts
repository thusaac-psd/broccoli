import { expect, test } from '@playwright/test';

import { mockApi, SYSTEM_OVERVIEW, SYSTEM_WORKERS, workersReply } from './api';

// Every list that grows with the size of a venue stays bounded: a page of it
// at a time, or its first items with a way to see the rest.

const worker = SYSTEM_WORKERS[0];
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
  const asked: string[] = [];
  await page.route('**/api/v1/admin/system/workers?**', (route) => {
    const url = new URL(route.request().url());
    asked.push(url.search);
    return route.fulfill({ json: workersReply(url, workers) });
  });
  await page.route('**/api/v1/admin/system/overview', (route) =>
    route.fulfill({
      json: {
        ...SYSTEM_OVERVIEW,
        workers_live: 40,
        workers_accepting: 40,
        incompatible_workers: Array.from({ length: 30 }, (_, i) => ({
          id: `old-${i + 1}`,
          version: '0.0.1',
        })),
      },
    }),
  );
  await page.goto('/admin/system');

  await expect(page.getByRole('tab', { name: /Workers/ })).toContainText('40');
  await expect(
    page.getByRole('cell').getByText('lab-pc-01', { exact: true }),
  ).toBeVisible();
  await expect(
    page.getByRole('cell').getByText('lab-pc-21', { exact: true }),
  ).toHaveCount(0);
  await page.getByRole('button', { name: 'Next page' }).click();
  await expect(
    page.getByRole('cell').getByText('lab-pc-21', { exact: true }),
  ).toBeVisible();
  expect(asked).toContain('?page=2&per_page=20');

  await page
    .getByPlaceholder('Search by ID, host, IP or version')
    .fill('lab-pc-33');
  await expect(
    page.getByRole('cell').getByText('lab-pc-33', { exact: true }),
  ).toBeVisible();
  await expect(
    page.getByRole('cell').getByText('lab-pc-21', { exact: true }),
  ).toHaveCount(0);

  const alert = page.getByRole('alert').filter({ hasText: 'old-1:' });
  await expect(alert.getByRole('listitem')).toHaveCount(5);
  await alert.getByRole('button', { name: 'Show 25 more' }).click();
  await expect(alert.getByRole('listitem')).toHaveCount(30);
  await alert.getByRole('button', { name: 'Show fewer' }).click();
  await expect(alert.getByRole('listitem')).toHaveCount(5);
});

test('the worker picker finds a worker of a large fleet on the server', async ({
  page,
}) => {
  await mockApi(page, 'admin');
  await page.route('**/api/v1/admin/system/workers?**', (route) =>
    route.fulfill({
      json: workersReply(new URL(route.request().url()), workers),
    }),
  );
  await page.goto('/problems/1?tab=coding');
  await page.getByRole('button', { name: '+ Add worker…' }).click();
  await expect(
    page.getByText('More match; keep typing to narrow.'),
  ).toBeVisible();
  await page
    .getByPlaceholder('Search by ID, host, IP or version')
    .fill('pc-37');
  await page.getByRole('button', { name: /^lab-pc-37/ }).click();
  await expect(page.getByText('lab-pc-37', { exact: true })).toBeVisible();
});
