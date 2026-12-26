import { expect, mockApi, test } from '../../../../packages/web/e2e/api';
import { STATIONS } from './routes';

// The staff's overview of a contest names what in its printing needs a person,
// and says nothing of a queue that moves.
const line = { name: /printer.* stalled/ };

test('a contest overview leads to the printer that stalled', async ({
  page,
}) => {
  await mockApi(page, 'admin', { plugins: ['print'] });
  await page.goto('/contests/1');
  const link = page.getByRole('main').getByRole('link', line);
  await expect(link).toHaveText('1 printer stalledhp-2');
  await expect(link).toHaveAttribute('href', '/contests/1/print');
});

test('a print queue that moves needs nobody', async ({ page }) => {
  await mockApi(page, 'admin', { plugins: ['print'] });
  const [desk] = STATIONS.data;
  const read = '**/api/v1/p/print/**/admin/stations?*';
  await page.route(read, (route) =>
    route.fulfill({
      json: {
        ...STATIONS,
        data: [{ ...desk, printers: desk.printers.slice(0, 1) }],
      },
    }),
  );
  const answered = page.waitForResponse(/\/admin\/stations\?/);
  await page.goto('/contests/1');
  await answered;
  await expect(
    page.getByRole('heading', { name: 'Needs attention' }),
  ).toBeVisible();
  await expect(page.getByRole('main').getByRole('link', line)).toHaveCount(0);
});

test('waiting jobs no printer takes, failed prints and approvals each lead to their jobs', async ({
  page,
}) => {
  await mockApi(page, 'admin', { plugins: ['print'] });
  const [desk] = STATIONS.data;
  await page.route('**/api/v1/p/print/**/admin/stations?*', (route) =>
    route.fulfill({
      json: {
        ...STATIONS,
        data: [{ ...desk, printers: desk.printers.slice(0, 1) }],
        unserved_jobs: [
          { room: 'Hall B', jobs: 3, job_ids: [1, 2, 3] },
          { room: null, jobs: 1, job_ids: [4] },
        ],
        failed_jobs: 2,
        approval_jobs: 1,
      },
    }),
  );
  await page.goto('/contests/1');
  const links = page.getByRole('main').getByRole('link', { name: /print/ });
  await expect(links).toHaveText([
    '4 print jobs waiting, no working printerHall B and No room',
    '2 prints failed',
    '1 print job awaiting approval',
  ]);
  const asked = page.waitForRequest(/\/admin\/jobs\?.*status=failed/);
  await links.nth(1).click();
  await asked;
});
