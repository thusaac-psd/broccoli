import { expect, type Page, test } from '@playwright/test';

import { contest, mockApi, NOW } from './api';

// Submit is offered only while it can be taken: not once the contest has
// ended by the server's clock, and not twice for one click while the first
// submission is still on its way to the server.

const submit = (page: Page) => page.getByRole('button', { name: 'Submit' });

// The server's clock says the contest ended a minute ago.
const ENDED = contest(1, 'Spring Training Contest 2026', -120, -1, 'ended');

for (const [viewer, closed] of [
  ['contestant', true],
  ['admin', false],
] as const) {
  test(`an ended contest's problem ${closed ? 'closes Submit and says the contest ended' : 'keeps Submit open for an organizer'}`, async ({
    page,
  }) => {
    await page.clock.install({ time: NOW });
    await mockApi(page, viewer);
    await page.route(/\/api\/v1\/contests\/1(\?|$)/, (route) =>
      route.fulfill({
        headers: { date: new Date(NOW).toUTCString() },
        json: ENDED,
      }),
    );
    await page.goto('/contests/1/problems/1?tab=coding');
    const ended = page.getByText('This contest has ended.');
    if (closed) {
      await expect(submit(page)).toBeDisabled();
      await expect(ended).toBeVisible();
    } else {
      await expect(submit(page)).toBeEnabled();
      await expect(ended).toBeHidden();
    }
  });
}

test('Submit is closed while a submission is on its way to the server', async ({
  page,
}) => {
  await page.clock.install({ time: NOW });
  await mockApi(page, 'contestant');
  let release: () => void = () => {};
  const held = new Promise<void>((resolve) => {
    release = resolve;
  });
  let sent = 0;
  await page.route(
    /\/api\/v1\/contests\/1\/problems\/1\/submissions$/,
    async (route) => {
      if (route.request().method() !== 'POST') return route.fallback();
      sent += 1;
      await held;
      return route.fulfill({
        status: 400,
        json: { code: 'VALIDATION_ERROR', message: 'empty' },
      });
    },
  );
  await page.goto('/contests/1/problems/1?tab=coding');
  await expect(submit(page)).toBeEnabled();

  await submit(page).click();
  await expect(submit(page)).toBeDisabled();
  expect(sent).toBe(1);

  release();
  await expect(submit(page)).toBeEnabled();
  expect(sent).toBe(1);
});
