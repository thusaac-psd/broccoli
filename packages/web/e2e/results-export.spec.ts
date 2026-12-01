import { readFile } from 'node:fs/promises';

import { expect, type Page, test } from '@playwright/test';

import { mockApi, NOW } from './api';

// A contest's scoreboard exports as CSV the table its board publishes: the
// real values in their own columns (username and display name apart, numbers
// as numbers, each problem's attempts and time), not the cells as drawn. A
// board with no table to publish (a bracket) offers no export.

const exportButton = (page: Page) =>
  page.getByRole('button', { name: 'Export CSV' });

async function exported(page: Page): Promise<string> {
  const download = page.waitForEvent('download');
  await exportButton(page).click();
  const file = await download;
  expect(file.suggestedFilename()).toMatch(/\.csv$/);
  return readFile((await file.path())!, 'utf8');
}

for (const [plugin, path, csv] of [
  [
    'icpc',
    '/contests/1/rankings',
    [
      'Rank,Username,Display name,Solved,Penalty,A attempts,A time (min),B attempts,B time (min),C attempts,C time (min)',
      '1,alice,Alice,1,23,2,3,3,,1,',
    ],
  ],
  [
    'ioi',
    '/contests/4/rankings',
    [
      'Rank,Username,Display name,Total score,Total time (s),C score',
      '1,alice,Alice,40,600,40',
    ],
  ],
] as const) {
  test(`an ${plugin.toUpperCase()} scoreboard exports the table it publishes`, async ({
    page,
  }) => {
    await page.clock.install({ time: NOW });
    await mockApi(page, 'admin', { plugins: [plugin] });
    await page.goto(path);
    await expect(page.getByRole('cell', { name: 'Alice' })).toBeVisible();
    expect(await exported(page)).toBe(`\uFEFF${csv.join('\r\n')}\r\n`);
  });
}

test('a bracket scoreboard offers no export', async ({ page }) => {
  await page.clock.install({ time: NOW });
  await mockApi(page, 'admin', { plugins: ['codelink-bracket'] });
  await page.goto('/contests/5/rankings');
  await expect(page.getByRole('heading', { name: 'Ranking' })).toBeVisible();
  await expect(exportButton(page)).toHaveCount(0);
});
