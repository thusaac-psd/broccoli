import { expect, test } from '@playwright/test';

import { mockApi, NOW, runClockUntil } from './api';

// When everyone signs in as a contest opens, a server too busy to check a
// password answers 503 with a Retry-After. The form tries again on its own,
// saying so, instead of leaving the contestant to guess when to click again.
test('a sign-in the server is too busy for is tried again after its Retry-After', async ({
  page,
}) => {
  await page.clock.install({ time: NOW });
  await mockApi(page, 'guest');
  const attempts: number[] = [];
  await page.route('**/api/v1/auth/login', async (route) => {
    attempts.push(await page.evaluate(() => performance.now()));
    if (attempts.length === 1) {
      return route.fulfill({
        status: 503,
        headers: { 'retry-after': '3' },
        json: { code: 'SIGN_IN_BUSY', message: 'busy' },
      });
    }
    return route.fulfill({
      json: {
        token: 'e2e',
        id: 2,
        username: 'alice',
        display_name: 'Alice',
        roles: ['contestant'],
        permissions: ['submission:submit'],
      },
    });
  });
  await page.goto('/login');
  await page.getByLabel('Username').fill('alice');
  await page.getByLabel('Password').fill('password123');
  await page.getByRole('button', { name: 'Sign In' }).click();

  await expect(
    page.getByText('Many people are signing in right now. Trying again…'),
  ).toBeVisible();
  await runClockUntil(
    page,
    () => expect(page).not.toHaveURL(/\/login/, { timeout: 500 }),
    { stepMs: 1_000, steps: 20 },
  );
  expect(attempts).toHaveLength(2);
  expect(attempts[1] - attempts[0]).toBeGreaterThanOrEqual(3_000);
});

// A database outage is no rush of people: the form says the service is
// unavailable while it tries again.
test('a sign-in during a database outage says the service is unavailable', async ({
  page,
}) => {
  await mockApi(page, 'guest');
  await page.route('**/api/v1/auth/login', (route) =>
    route.fulfill({
      status: 503,
      headers: { 'retry-after': '30' },
      json: { code: 'DATABASE_UNAVAILABLE', message: 'database unavailable' },
    }),
  );
  await page.goto('/login');
  await page.getByLabel('Username').fill('alice');
  await page.getByLabel('Password').fill('password123');
  await page.getByRole('button', { name: 'Sign In' }).click();

  await expect(
    page.getByText('The service is unavailable right now. Trying again…'),
  ).toBeVisible();
  await expect(page.getByText(/Many people are signing in/)).toHaveCount(0);
});
