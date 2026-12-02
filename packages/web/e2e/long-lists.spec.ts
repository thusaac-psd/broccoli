import { expect, test } from '@playwright/test';

import { mockApi, SYSTEM_WORKERS, systemPage, workersReply } from './api';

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

test('the system page shows many queues a page at a time', async ({ page }) => {
  await mockApi(page, 'admin');
  const queues = Array.from({ length: 40 }, (_, i) => ({
    name: `operation_tasks:reply:server-${String(i + 1).padStart(2, '0')}`,
    depth: 0,
    breakdown: { unread: 0, pending: 0 },
  }));
  const asked: string[] = [];
  await page.route('**/api/v1/admin/system/queues?**', (route) => {
    const url = new URL(route.request().url());
    asked.push(url.search);
    const { rows, pagination } = systemPage(url, queues, ['name']);
    return route.fulfill({ json: { queues: rows, pagination } });
  });
  await page.goto('/admin/system?tab=infra');

  const cell = (name: string) =>
    page.getByRole('cell').getByText(`operation_tasks:reply:server-${name}`, {
      exact: true,
    });
  await expect(cell('01')).toBeVisible();
  await expect(cell('21')).toHaveCount(0);
  await page.getByRole('button', { name: 'Next page' }).click();
  await expect(cell('21')).toBeVisible();
  expect(asked).toContain('?page=2&per_page=20');

  await page.getByPlaceholder('Search queues').fill('server-33');
  await expect(cell('33')).toBeVisible();
  await expect(cell('21')).toHaveCount(0);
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
