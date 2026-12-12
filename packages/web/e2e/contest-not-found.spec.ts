import { expect, test } from '@playwright/test';

import { mockApi } from './api';

// A contest that does not exist (an old link to a deleted one) is one page
// saying so, and the app asks the server about it a few times, not once per
// render: a refetch of it must not remount the panels that ask again.
test('a deleted contest says so once and stops asking', async ({ page }) => {
  await mockApi(page, 'admin');
  let asked = 0;
  await page.route(/\/api\/v1\/contests\/99(\?.*)?$/, (route) => {
    asked += 1;
    return route.fulfill({
      status: 404,
      json: { code: 'NOT_FOUND', message: 'Contest not found' },
    });
  });
  await page.goto('/contests/99');
  await expect(
    page.getByRole('heading', { name: 'Contest not found' }),
  ).toBeVisible();
  // Real time on purpose: a render loop asks again without any timer, so
  // page.clock would not show it.
  // eslint-disable-next-line no-restricted-syntax
  await page.waitForTimeout(2000);
  expect(asked).toBeLessThan(10);
  await expect(page.getByRole('link', { name: 'Overview' })).toHaveCount(0);
});
