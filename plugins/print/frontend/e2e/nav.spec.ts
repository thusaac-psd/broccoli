import {
  expect,
  mockApi,
  openStaffSearch,
  type Page,
  test,
} from '../../../../packages/web/e2e/api';

/** A phone draws the sidebar as a drawer. */
async function openSidebar(page: Page) {
  if (page.viewportSize()!.width < 768) {
    await page.getByRole('button', { name: 'Toggle sidebar' }).click();
  }
}

test('the staff search finds the print queue', async ({ page }) => {
  await mockApi(page, 'admin', { plugins: ['print'] });
  await page.goto('/contests/1');
  await openStaffSearch(page);
  await page.getByRole('combobox').fill('print');
  await page.getByRole('option', { name: 'Print queue' }).click();
  await expect(page).toHaveURL(/\/contests\/1\/print$/);
});

test('the sidebar counts the waiting jobs, and leaves printing out where it is off', async ({
  page,
}) => {
  await mockApi(page, 'admin', { plugins: ['print'] });
  let summary = { enabled: true, waiting: 3 };
  await page.route('**/api/plugins/print/contests/1/summary', (route) =>
    route.fulfill({ json: summary }),
  );
  await page.goto('/contests/1');
  await openSidebar(page);
  await expect(page.getByLabel('3 print jobs waiting')).toBeVisible();

  summary = { enabled: false, waiting: 0 };
  const answered = page.waitForResponse(/\/contests\/1\/summary$/);
  await page.reload();
  await openSidebar(page);
  await answered;
  await expect(page.getByRole('link', { name: 'Overview' })).toBeVisible();
  await expect(page.getByRole('link', { name: 'Print queue' })).toHaveCount(0);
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
  await openStaffSearch(page);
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
