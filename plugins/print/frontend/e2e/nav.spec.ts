import { expect, mockApi, test } from '../../../../packages/web/e2e/api';

test('the staff search finds the print queue', async ({ page }) => {
  await mockApi(page, 'admin', { plugins: ['print'] });
  await page.goto('/contests/1');
  await page.getByRole('button', { name: 'Search' }).click();
  await page.getByRole('combobox').fill('print');
  await page.getByRole('option', { name: 'Print queue' }).click();
  await expect(page).toHaveURL(/\/contests\/1\/print$/);
});
