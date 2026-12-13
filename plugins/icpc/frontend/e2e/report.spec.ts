import { readFile } from 'node:fs/promises';

import { expect, mockApi, test } from '../../../../packages/web/e2e/api';

// The host's contest report saves the final ranking the ICPC board exports.

test('the contest report saves the ICPC ranking', async ({ page }) => {
  await mockApi(page, 'admin', { plugins: ['icpc'], contestType: 'icpc' });
  await page.goto('/contests/1/report');
  await page.getByRole('tab', { name: 'Final ranking' }).click();
  await expect(page.getByText('Alice')).toBeVisible();

  const download = page.waitForEvent('download');
  await page.getByRole('button', { name: 'Export report and archive' }).click();
  // Files are stored uncompressed, so the ranking's name and text are in
  // the archive's bytes as they are.
  const bytes = await readFile((await (await download).path())!);
  expect(bytes.includes('ranking.csv')).toBe(true);
  expect(bytes.includes('Rank,Username,Display name')).toBe(true);
});
