import { expect, mockApi, test } from '../../../../packages/web/e2e/api';

test('the staff search finds the print queue', async ({ page }) => {
  await mockApi(page, 'admin', { plugins: ['print'] });
  await page.goto('/contests/1');
  await page.getByRole('button', { name: 'Search' }).click();
  await page.getByRole('combobox').fill('print');
  await page.getByRole('option', { name: 'Print queue' }).click();
  await expect(page).toHaveURL(/\/contests\/1\/print$/);
});

test('the staff search opens the contest settings on a printing setting', async ({
  page,
}) => {
  await mockApi(page, 'admin', { plugins: ['print'] });
  await page.route('**/api/v1/contests/1/config', (route) =>
    route.fulfill({
      json: [
        {
          plugin_id: 'print',
          namespace: 'print',
          config: { enabled: false },
          config_withheld: false,
          position: 0,
          json_schema: {
            type: 'object',
            title: 'Printing',
            properties: {
              enabled: { type: 'boolean', title: 'Enable printing' },
            },
          },
        },
      ],
    }),
  );
  await page.goto('/contests/1');
  await page.getByRole('button', { name: 'Search' }).click();
  await page.getByRole('combobox').fill('enable printing');
  await page
    .getByRole('group', { name: 'Contest settings' })
    .getByRole('option')
    .first()
    .click();
  await expect(
    page.getByRole('tab', { name: 'Printing', selected: true }),
  ).toBeVisible();
});
