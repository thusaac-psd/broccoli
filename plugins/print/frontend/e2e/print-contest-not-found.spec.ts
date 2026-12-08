import { expect, mockApi, test } from '../../../../packages/web/e2e/api';

// The print queue of a contest that does not exist is the same not-found
// page as the contest's own pages, not a queue whose panels fail one by one.
test("a deleted contest's print queue says the contest is not found", async ({
  page,
}) => {
  await mockApi(page, 'admin', { plugins: ['print'] });
  await page.route(/\/api\/v1\/contests\/99(\?.*)?$/, (route) =>
    route.fulfill({
      status: 404,
      json: { code: 'NOT_FOUND', message: 'Contest not found' },
    }),
  );
  await page.goto('/contests/99/print');
  await expect(
    page.getByRole('heading', { name: 'Contest not found' }),
  ).toBeVisible();
  await expect(page.getByRole('tab', { name: 'Jobs' })).toHaveCount(0);
});
