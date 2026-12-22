import { expect, mockApi, test } from '../../../../packages/web/e2e/api';

// The staff's overview of a contest counts the balloons waiting among what
// needs attention, and leads to them.
test('a contest overview leads to the balloons waiting', async ({ page }) => {
  await mockApi(page, 'admin', { plugins: ['balloons'] });
  await page.goto('/contests/1');
  const line = page
    .getByRole('main')
    .getByRole('link', { name: '3 balloons waiting' });
  await expect(line).toHaveAttribute('href', '/contests/1/balloons');
});
