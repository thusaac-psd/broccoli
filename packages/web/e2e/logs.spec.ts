import { expect, test } from '@playwright/test';

import { mockApi } from './api';

const LINES = [
  {
    seq: 1,
    level: 'info',
    text: '2026-06-01T09:58:00.120000Z  INFO judge{submission_id=42}: Judged verdict="Accepted" took=812ms',
  },
  {
    seq: 2,
    level: 'warn',
    text: '2026-06-01T09:58:01.004000Z  WARN sandbox: Box busy box=3 retry=true',
  },
  {
    seq: 3,
    level: 'error',
    text: '2026-06-01T09:58:02.500000Z ERROR mq: Lost Redis body={"code":"QUEUE_UNAVAILABLE"}',
  },
];

test('a node’s log reads coloured, with what the search found marked', async ({
  page,
}) => {
  await mockApi(page, 'admin');
  const asked: (string | null)[] = [];
  await page.route('**/api/v1/admin/system/logs?*', (route) => {
    const q = new URL(route.request().url()).searchParams.get('q');
    asked.push(q);
    const lines = q
      ? LINES.filter((l) => l.text.toLowerCase().includes(q.toLowerCase()))
      : LINES;
    return route.fulfill({
      json: {
        role: 'worker',
        node: 'lab-pc-07',
        answered: true,
        lines,
        latest_seq: 3,
        oldest_seq: 1,
        truncated: false,
      },
    });
  });
  await page.goto('/admin/system?tab=logs&node=worker:lab-pc-07');
  const log = page.getByRole('log');
  await expect(log.getByText('WARN', { exact: true })).toBeVisible();
  await expect(log.getByText('submission_id', { exact: true })).toBeVisible();
  await expect(log.locator('mark')).toHaveCount(0);

  await page.getByRole('searchbox').fill('BOX');
  await expect(log.locator('mark')).toHaveText(['box', 'Box', 'box']);
  await expect(log).toContainText('2026-06-01T09:58:01.004000Z  WARN sandbox');
  expect(asked.at(-1)).toBe('BOX');
});

test('picking a worker or a server from the picker reads its log', async ({
  page,
}) => {
  await mockApi(page, 'admin');
  const asked: { role: string | null; node: string | null }[] = [];
  await page.route('**/api/v1/admin/system/logs?*', (route) => {
    const params = new URL(route.request().url()).searchParams;
    const role = params.get('role');
    const node = params.get('node');
    asked.push({ role, node });
    return route.fulfill({
      json: {
        role,
        node,
        answered: true,
        lines: LINES,
        latest_seq: 3,
        oldest_seq: 1,
        truncated: false,
      },
    });
  });
  await page.goto('/admin/system?tab=logs');

  await page.getByRole('button', { name: 'Pick a server or worker' }).click();
  await page.getByRole('button', { name: /lab-pc-07/ }).click();
  await expect(page).toHaveURL(/node=worker%3Alab-pc-07/);
  await expect(page.getByRole('log')).toContainText('Box busy');
  expect(asked.at(-1)).toEqual({ role: 'worker', node: 'lab-pc-07' });

  await page.getByRole('button', { name: 'Worker lab-pc-07' }).click();
  await page
    .getByRole('button', { name: 'Server server-8f3a2c1d9e7b4a6f' })
    .click();
  await expect(page).toHaveURL(/node=server%3Aserver-8f3a2c1d9e7b4a6f/);
  await expect
    .poll(() => asked.at(-1))
    .toEqual({ role: 'server', node: 'server-8f3a2c1d9e7b4a6f' });
});
