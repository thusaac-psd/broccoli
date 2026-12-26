import { expect, test } from '@playwright/test';

import { mockApi, NOW, SYSTEM_OVERVIEW } from './api';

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

test('a quiet or degraded source alerts and the broadcast tab lists the sources in trouble first, by key label and hint, with what each reported', async ({
  page,
}) => {
  await mockApi(page, 'admin');
  await page.route('**/api/v1/admin/system/overview', (route) =>
    route.fulfill({
      json: {
        ...SYSTEM_OVERVIEW,
        alerts: [
          {
            kind: 'broadcast_silent',
            topic: 'system',
            severity: 'critical',
            count: 1,
            contest_id: 1,
          },
          {
            kind: 'broadcast_degraded',
            topic: 'system',
            severity: 'warning',
            count: 1,
            contest_id: 1,
          },
          {
            kind: 'broadcast_not_streaming',
            topic: 'system',
            severity: 'warning',
            count: 1,
            contest_id: 1,
          },
        ],
      },
    }),
  );
  const source = (
    source: string,
    health: 'silent' | 'degraded' | 'behind' | 'live',
    seenAgo: number,
  ) => ({
    contest_id: 1,
    source,
    kind: health === 'degraded' ? 'relay' : 'overlay',
    health,
    key_label: 'OBS, production desk',
    key_hint: 'x9Qa',
    showing: 'board',
    show_version: 12,
    data_age_ms: health === 'behind' ? 4200 : 300,
    release: '1.4.0',
    address: '10.0.0.21',
    first_seen_at: '2026-06-01T08:00:00Z',
    last_seen_at: new Date(NOW - seenAgo * 1000).toISOString(),
    issues:
      health === 'silent'
        ? [
            {
              condition: 'crash',
              summary:
                "TypeError: Cannot read properties of undefined (reading 'rows')",
              detail: 'at Board (https://c.example/assets/overlay.js:1:42)',
              release: '1.4.0',
              count: 3,
              first_at: new Date(NOW - 120_000).toISOString(),
              last_at: new Date(NOW - 50_000).toISOString(),
            },
            {
              condition: 'reloaded',
              summary: 'Reloaded after 25 s silent',
              detail: null,
              release: '1.4.0',
              count: 1,
              first_at: new Date(NOW - 20_000).toISOString(),
              last_at: new Date(NOW - 20_000).toISOString(),
            },
          ]
        : [],
  });
  await page.route('**/api/v1/admin/system/broadcast-sources*', (route) =>
    route.fulfill({
      json: {
        contests: [
          {
            id: 1,
            title: 'Finals',
            silent: 1,
            degraded: 1,
            behind: 1,
            live: 1,
          },
          {
            id: 2,
            title: 'Warm-up',
            silent: 0,
            degraded: 0,
            behind: 0,
            live: 1,
          },
        ],
        sources: [
          source('program@obs-main', 'silent', 45),
          source('relay', 'degraded', 1),
          source('lower@obs-main', 'behind', 2),
          source('board@obs-spare', 'live', 1),
        ],
        pagination: { page: 1, per_page: 20, total: 4, total_pages: 1 },
      },
    }),
  );
  await page.goto('/admin/system');
  await expect(
    page.getByText('1 broadcast source has gone quiet'),
  ).toBeVisible();
  await expect(page.getByText('1 broadcast source is degraded')).toBeVisible();
  await expect(page.getByText('1 stream is off')).toBeVisible();
  await page
    .getByRole('link', { name: 'View broadcast sources' })
    .first()
    .click();
  await expect(page).toHaveURL(/tab=broadcast/);
  await expect(page.getByRole('tab', { name: /Broadcast/ })).toHaveAttribute(
    'aria-selected',
    'true',
  );
  const rows = page.locator('tr[data-health]');
  await expect(rows).toHaveCount(4);
  await expect(rows.first()).toHaveAttribute('data-health', 'silent');
  await expect(rows.nth(1)).toHaveAttribute('data-health', 'degraded');
  await expect(rows.nth(1)).toContainText('Degraded');
  await expect(rows.first()).toContainText('program@obs-main');
  await expect(rows.first()).toContainText('ends …x9Qa');
  // What the silent overlay reported shows under it.
  await expect(page.getByText('Page error')).toBeVisible();
  await expect(page.getByText('Reloaded after going silent')).toBeVisible();
  await expect(page.getByText(/^3 times · 5\ds ago$/)).toBeVisible();
  await expect(page.getByRole('button', { name: /Finals/ })).toContainText(
    '3 need attention',
  );
});

test('who may not manage contests sees no broadcast tab', async ({ page }) => {
  await mockApi(page, 'admin');
  await page.route('**/api/v1/auth/refresh', (route) =>
    route.fulfill({
      json: {
        token: 'e2e',
        expires_in: 300,
        id: 1,
        username: 'admin',
        display_name: 'Admin',
        roles: ['operator'],
        permissions: ['system:view'],
      },
    }),
  );
  await page.goto('/admin/system?tab=broadcast');
  await expect(page.getByRole('tab', { name: /Overview/ })).toHaveAttribute(
    'aria-selected',
    'true',
  );
  await expect(page.getByRole('tab', { name: /Broadcast/ })).toHaveCount(0);
});

// A report can wait for hours, past the window the list opens with, so its
// alert opens the unhandled reports of the whole day.
test("the reports alert opens the unhandled reports it counts, and a reload keeps the list's filters", async ({
  page,
}) => {
  await mockApi(page, 'admin');
  await page.route('**/api/v1/admin/system/overview', (route) =>
    route.fulfill({
      json: {
        ...SYSTEM_OVERVIEW,
        alerts: [
          {
            kind: 'technical_reports',
            topic: 'system',
            severity: 'warning',
            count: 1,
            seconds: null,
            newest_at: new Date(NOW).toISOString(),
            contest_id: null,
          },
        ],
      },
    }),
  );
  await page.goto('/admin/system');
  const asked = () =>
    page.waitForRequest((request) =>
      request.url().includes('/admin/system/client-issues?'),
    );
  const query = async (request: ReturnType<typeof asked>) => {
    const params = new URL((await request).url()).searchParams;
    return ['kind', 'open_only', 'since_minutes'].map((k) => params.get(k));
  };
  const first = asked();
  await page.getByRole('link', { name: 'Read reports' }).click();
  expect(await query(first)).toEqual(['report', 'true', '1440']);
  const again = asked();
  await page.reload();
  expect(await query(again)).toEqual(['report', 'true', '1440']);
});

test('a live updates change that never reaches the server says so and can be tried again', async ({
  page,
}) => {
  await mockApi(page, 'admin');
  await page.route('**/api/v1/admin/settings/live-updates', (route) =>
    route.request().method() === 'PUT'
      ? route.abort()
      : route.fulfill({ json: { on: true } }),
  );
  await page.goto('/admin/system?tab=infra');
  const live = page.locator('#live-updates-on');
  await live.click();
  await expect(page.locator('[data-sonner-toast]')).toBeVisible();
  await expect(live).toBeEnabled();
  await expect(live).toBeChecked();
});
