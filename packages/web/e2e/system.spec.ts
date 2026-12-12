import { expect, test } from '@playwright/test';

import { mockApi, SYSTEM_OVERVIEW } from './api';

test('the operations page says no worker takes work, counts the waiting backlog and no refusing worker as capacity', async ({
  page,
}) => {
  await mockApi(page, 'admin');
  await page.goto('/admin/system');
  await expect(page.getByText('No worker is taking work')).toBeVisible();
  const tile = (label: string) =>
    page
      .getByText(label, { exact: true })
      .locator('xpath=following-sibling::p[1]');
  await expect(tile('Workers taking work')).toHaveText('0');
  await expect(tile('Waiting')).toHaveText('3');
  await page.getByRole('tab', { name: /Workers/ }).click();
  await expect(
    page.getByRole('cell', { name: 'Not taking work' }),
  ).toBeVisible();
  await expect(page.getByText('Missing tools: broccoli-compare')).toBeVisible();
});

test('a judging hold shows on every admin page with its reason and a way to release it', async ({
  page,
}) => {
  await mockApi(page, 'admin');
  await page.route('**/api/v1/admin/system/overview', (route) =>
    route.fulfill({
      json: {
        ...SYSTEM_OVERVIEW,
        holds: [
          {
            id: 1,
            problem_id: null,
            problem_title: null,
            reason: 'Workers are being restarted',
            held_by: 'Admin',
            held_at: '2026-06-01T09:55:00Z',
            waiting: 3,
          },
        ],
      },
    }),
  );
  await page.goto('/admin/plugins');
  await expect(page.getByText('All judging is held')).toBeVisible();
  await expect(page.getByText('Workers are being restarted')).toBeVisible();
  await expect(page.getByRole('button', { name: 'Release' })).toBeVisible();
});

// What a server lacks reads as the UI language lists names.
for (const [locale, text] of [
  [
    'en',
    'Lacks, while another server serves it: alpha-rules, beta-rules, and sample-plugin',
  ],
  ['zh-CN', 'alpha-rules、beta-rules和sample-plugin'],
] as const) {
  test(`a server that lacks plugins lists them as ${locale} lists names`, async ({
    page,
  }) => {
    await page.addInitScript(
      (l) => localStorage.setItem('broccoli-locale', l),
      locale,
    );
    await mockApi(page, 'admin');
    await page.route('**/api/v1/admin/system/overview', (route) =>
      route.fulfill({
        json: {
          ...SYSTEM_OVERVIEW,
          servers: [
            {
              server_id: 'server-1',
              ready: false,
              missing: ['alpha-rules', 'beta-rules', 'sample-plugin'],
            },
          ],
        },
      }),
    );
    await page.goto('/admin/system?tab=infra');
    await expect(page.getByText(text)).toBeVisible();
  });
}

test('waiting questions alert on the operations page and lead to the contest desk', async ({
  page,
}) => {
  await mockApi(page, 'admin');
  await page.route('**/api/v1/admin/system/overview', (route) =>
    route.fulfill({
      json: {
        ...SYSTEM_OVERVIEW,
        alerts: [
          {
            kind: 'questions_waiting',
            topic: 'questions',
            severity: 'critical',
            count: 3,
            seconds: 1000,
            newest_at: '2026-06-01T09:58:00Z',
            contest_id: 1,
          },
        ],
      },
    }),
  );
  await page.goto('/admin/system');
  await expect(
    page.getByText('3 questions waiting for an answer'),
  ).toBeVisible();
  await expect(page.getByText('The oldest has waited 16m 40s.')).toBeVisible();
  await expect(page.getByRole('link', { name: 'Open Q&A' })).toHaveAttribute(
    'href',
    '/contests/1/qa',
  );
});

test('a system admin sees each WeCom group bot with its key hidden', async ({
  page,
}) => {
  await mockApi(page, 'admin');
  await page.route('**/api/v1/admin/alert-channels', (route) =>
    route.fulfill({
      json: [
        {
          id: 1,
          name: 'Ops group',
          webhook: 'https://qyapi.weixin.qq.com/…3f9a',
          system_alerts: true,
          question_alerts: false,
          locale: 'en',
          created_at: '2026-06-01T09:00:00Z',
        },
      ],
    }),
  );
  await page.goto('/admin/system');
  await page.getByRole('button', { name: 'Group bots' }).click();
  const dialog = page.getByRole('dialog');
  await expect(dialog.getByText('Ops group')).toBeVisible();
  await expect(
    dialog.getByText('https://qyapi.weixin.qq.com/…3f9a', { exact: false }),
  ).toBeVisible();
  await expect(
    dialog.getByRole('switch', { name: 'System alerts' }),
  ).toBeChecked();
  await expect(dialog.getByRole('switch', { name: 'Q&A' })).not.toBeChecked();
});
