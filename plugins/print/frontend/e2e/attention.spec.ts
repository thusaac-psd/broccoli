import { expect, mockApi, test } from '../../../../packages/web/e2e/api';
import { STATIONS } from './routes';

// The staff's overview of a contest names a printer that stopped among what
// needs attention, and says nothing of a queue that moves.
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
