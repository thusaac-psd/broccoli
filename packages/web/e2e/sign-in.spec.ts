import { expect, type Page, test } from '@playwright/test';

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
        expires_in: 300,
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
  await page.getByRole('button', { name: 'Sign in' }).click();

  await expect(
    page.getByText('Too many sign-ins right now. Retrying…'),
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
  await page.getByRole('button', { name: 'Sign in' }).click();

  await expect(page.getByText('Service unavailable. Retrying…')).toBeVisible();
  await expect(page.getByText(/Too many sign-ins/)).toHaveCount(0);
});

/** The session the server ended: every refresh of it is refused. */
async function refuseRefresh(page: Page) {
  await page.route('**/api/v1/auth/refresh', (route) =>
    route.fulfill({
      status: 401,
      json: { code: 'TOKEN_INVALID', message: 'revoked' },
    }),
  );
}

// The dialog that says a session ended leads to the sign-in form, so on the
// form itself it would only cover it.
test('an ended session does not cover the sign-in form', async ({ page }) => {
  await mockApi(page, 'contestant');
  await refuseRefresh(page);
  await page.goto('/login?next=/contests/1');
  await expect(page.getByLabel('Username')).toBeEditable();
  await expect(page.getByRole('dialog')).toHaveCount(0);
  // Leaving the form without signing in does not bring it up again.
  await page.getByRole('link', { name: 'Sign up' }).click();
  await expect(page).toHaveURL(/\/register/);
  await expect(page.getByRole('dialog')).toHaveCount(0);
});

test('the sign-in page says who is signed in already', async ({ page }) => {
  await mockApi(page, 'contestant');
  await page.goto('/login?next=/contests/1');
  await expect(page.getByText('You are signed in as Alice.')).toBeVisible();
  await expect(page.getByLabel('Password')).toHaveCount(0);
  await page.getByRole('link', { name: 'Continue' }).click();
  await expect(page).toHaveURL(/\/contests\/1$/);
});

// The tab being typed in is often not the one that learns of it first.
test('a session that ends in one tab is ended, and signed in again, in the others', async ({
  page,
  context,
}) => {
  const hint = (value: string) =>
    page.evaluate(
      (v) => localStorage.setItem('broccoli_session_user', v),
      value,
    );
  await mockApi(page, 'contestant');
  await page.goto('/login');
  await expect(page.getByText('You are signed in as Alice.')).toBeVisible();
  const other = await context.newPage();
  await mockApi(other, 'contestant');
  await other.goto('/contests/1');
  const heading = other.getByRole('heading', {
    name: 'Spring Training Contest 2026',
  });
  await expect(heading).toBeVisible();

  await hint('expired');
  const dialog = other.getByRole('dialog');
  await expect(dialog.getByText('Your session has ended')).toBeVisible();

  await hint('2');
  await expect(dialog).toHaveCount(0);
  await expect(heading).toBeVisible();
});
