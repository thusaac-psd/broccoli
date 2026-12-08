import { expect, mockApi, NOW, test } from '../../../../packages/web/e2e/api';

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

// A runner (`contest:assist` without `contest:manage`) is answered not-found
// for a contest outside its activation window, yet opens its print queue
// before then to check it: the page is theirs, not the contest page.
test('a runner opens the print queue of a contest not yet open to them', async ({
  page,
}) => {
  await mockApi(page, 'admin', { plugins: ['print'] });
  await page.route('**/api/v1/auth/refresh', (route) =>
    route.fulfill({
      headers: { date: new Date(NOW).toUTCString() },
      json: {
        token: 'e2e',
        expires_in: 300,
        id: 1,
        username: 'runner',
        display_name: 'Runner',
        roles: ['runner'],
        permissions: ['contest:assist'],
      },
    }),
  );
  // The queue's jobs are answered only once the contest's not-found has
  // been, so the page shows them only if that answer did not replace it.
  let notFoundSent: () => void = () => {};
  const notFound = new Promise<void>((resolve) => (notFoundSent = resolve));
  await page.route(/\/api\/v1\/contests\/99(\?.*)?$/, async (route) => {
    await route.fulfill({
      status: 404,
      json: { code: 'NOT_FOUND', message: 'Contest not found' },
    });
    notFoundSent();
  });
  await page.route('**/api/plugins/print/admin/jobs*', async (route) => {
    await notFound;
    await route.fulfill({
      json: {
        data: [],
        pagination: { page: 1, per_page: 25, total: 0, total_pages: 0 },
      },
    });
  });
  await page.goto('/contests/99/print');
  await expect(page.getByText('No print jobs yet')).toBeVisible();
  await expect(
    page.getByRole('heading', { name: 'Contest not found' }),
  ).toHaveCount(0);
});
