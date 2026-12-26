import { expect, test } from '@playwright/test';

import { mockApi, openFilters } from './api';

function message(id: number) {
  return {
    id,
    message_id: `stuck-submission-${id}`,
    message_type: 'stuck_submission',
    submission_id: 100 + id,
    error_code: 'PLUGIN_TRAP',
    error_message: 'the evaluator trapped',
    retry_count: 3,
    first_failed_at: '2026-12-01T08:00:00Z',
    created_at: '2026-12-01T08:00:00Z',
    last_failed_at: '2026-12-01T08:00:00Z',
    resolved: false,
    resolved_at: null,
    resolved_by: null,
  };
}

// The DLQ list filters by what an operator triages by, and a bulk action
// takes the messages picked, or every message the filters match, as one
// request the server selects by with the same filter.
test('the DLQ filters by error code, contest and problem by name, and retries every match at once', async ({
  page,
}) => {
  await mockApi(page, 'admin');
  const listed: URLSearchParams[] = [];
  const retried: unknown[] = [];
  await page.route(/\/api\/v1\/dlq\/stats$/, (route) =>
    route.fulfill({
      json: {
        total_unresolved: 30,
        total_resolved: 0,
        unresolved_by_message_type: {
          operation_task: 0,
          stuck_submission: 30,
          stuck_code_run: 0,
          stuck_submission_judgement: 0,
          hook_event: 0,
        },
        unresolved_by_error_code: { PLUGIN_TRAP: 30 },
      },
    }),
  );
  await page.route(/\/api\/v1\/dlq\?/, (route) => {
    listed.push(new URL(route.request().url()).searchParams);
    return route.fulfill({
      json: {
        data: Array.from({ length: 25 }, (_, i) => message(i + 1)),
        pagination: { page: 1, per_page: 25, total: 30, total_pages: 2 },
      },
    });
  });
  await page.route(/\/api\/v1\/dlq\/bulk-retry$/, (route) => {
    retried.push(route.request().postDataJSON());
    return route.fulfill({ json: { retried: 30, skipped: 0, errors: [] } });
  });

  await page.goto('/admin/dlq');
  await openFilters(page);
  await page.getByRole('button', { name: 'All error codes' }).click();
  await page.getByRole('menuitem', { name: 'PLUGIN_TRAP' }).click();
  // A contest is picked by its title, and a problem in it by its label.
  await page.getByRole('button', { name: 'Contest' }).click();
  await page
    .getByRole('combobox', { name: 'Search contests by title or ID' })
    .fill('spring');
  await page
    .getByRole('option', { name: /Spring Training Contest 2026/ })
    .click();
  await expect(
    page.getByRole('button', { name: 'Contest: Spring Training Contest 2026' }),
  ).toBeVisible();
  await page.getByRole('button', { name: 'Problem' }).click();
  await page
    .getByRole('combobox', { name: 'Search by label, title or ID' })
    .fill('B');
  await expect(page.getByRole('option')).toHaveCount(1);
  await page.keyboard.press('Enter');
  await expect(
    page.getByRole('button', {
      name: 'Problem: Shortest Path on a Very Long Named Grid Problem',
    }),
  ).toBeVisible();
  await expect(page).toHaveURL(/error=PLUGIN_TRAP/);
  await expect(page).toHaveURL(/contest=1/);
  await expect(page).toHaveURL(/problem=2/);
  await expect.poll(() => listed.at(-1)?.get('problem_id')).toBe('2');
  expect(listed.at(-1)?.get('contest_id')).toBe('1');
  expect(listed.at(-1)?.get('error_code')).toBe('PLUGIN_TRAP');
  expect(listed.at(-1)?.get('resolved')).toBe('false');

  await page.getByLabel('Select every message on this page').check();
  await expect(page.getByText('25 selected')).toBeVisible();
  await page.getByRole('button', { name: 'Select all 30 matches' }).click();
  await expect(page.getByText('All 30 matches are selected')).toBeVisible();

  await page.getByRole('button', { name: 'Retry', exact: true }).click();
  const dialog = page.getByRole('dialog');
  await expect(dialog).toContainText('Retry 30 messages?');
  await dialog.getByRole('button', { name: 'Retry' }).click();
  await expect(page.getByText('Retried 30, skipped 0.')).toBeVisible();
  expect(retried).toEqual([
    {
      filter: {
        resolved: false,
        error_code: 'PLUGIN_TRAP',
        contest_id: 1,
        problem_id: 2,
      },
    },
  ]);
});

test('a dead letter opens by keyboard and is marked resolved after a confirm', async ({
  page,
}) => {
  await mockApi(page, 'admin');
  const calls: string[] = [];
  await page.route(/\/api\/v1\/dlq\?/, (route) =>
    route.fulfill({
      json: {
        data: [message(1)],
        pagination: { page: 1, per_page: 25, total: 1, total_pages: 1 },
      },
    }),
  );
  await page.route(/\/api\/v1\/dlq\/1$/, (route) => {
    calls.push(route.request().method());
    return route.request().method() === 'GET'
      ? route.fulfill({
          json: { ...message(1), payload: {}, retry_history: [] },
        })
      : route.abort();
  });
  await page.goto('/admin/dlq');
  const row = page.getByRole('button', { name: 'stuck-submission-1' });
  await row.focus();
  await page.keyboard.press('Enter');
  const detail = page.getByRole('dialog').first();
  await detail.getByRole('button', { name: 'Mark resolved' }).click();
  expect(calls).not.toContain('DELETE');
  await page
    .getByRole('dialog', { name: /^Mark this message as resolved/ })
    .getByRole('button', { name: 'Mark resolved' })
    .click();
  await expect(page.getByText('Cannot reach the server.')).toBeVisible();
  expect(calls).toContain('DELETE');
});
