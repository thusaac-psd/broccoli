import {
  expect,
  mockApi,
  NOW,
  runClockUntil,
  test,
} from '../../../../packages/web/e2e/api';
import { checkPage } from '../../../../packages/web/e2e/page-check';

// The print queue page, checked as every page is.
for (const theme of ['light', 'dark']) {
  test(`admin /contests/:id/print (${theme})`, async ({ page }, info) => {
    await checkPage(page, info, {
      viewer: 'admin',
      path: '/contests/1/print',
      theme,
      served: { plugins: ['print'] },
    });
  });
}

const UNAVAILABLE = {
  status: 503,
  json: { code: 'SERVICE_UNAVAILABLE', message: 'unavailable' },
};

// A queue that cannot be loaded says so, with a retry: it never shows as
// empty, and it never stays loading while the server keeps failing.
test('the print queue with its backend down says it could not load the jobs', async ({
  page,
}) => {
  await page.clock.install({ time: NOW });
  await mockApi(page, 'admin', { plugins: ['print'] });
  await page.route('**/api/v1/p/print/**', (route) =>
    route.fulfill(UNAVAILABLE),
  );
  await page.goto('/contests/1/print');
  await expect(
    page.getByRole('heading', { name: 'Print Queue' }),
  ).toBeVisible();

  // A busy server is waited out: six retries, at most 16 s apart.
  await runClockUntil(page, () =>
    expect(page.getByRole('button', { name: 'Retry' })).toBeVisible({
      timeout: 500,
    }),
  );
  await expect(page.getByText('No print jobs')).toHaveCount(0);
});
