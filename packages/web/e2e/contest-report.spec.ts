import { readFile } from 'node:fs/promises';

import { expect, mockApi, REPORT, test } from './api';

// The post-contest report: one button saves the report as a ZIP, built in
// the browser so it works on a closed network, and starts an archive.

/** The file names an archive's central directory lists. */
function zipNames(bytes: Buffer): string[] {
  const end = bytes.length - 22;
  expect(bytes.readUInt32LE(end)).toBe(0x06054b50);
  let at = bytes.readUInt32LE(end + 16);
  const names = [];
  for (let i = 0; i < bytes.readUInt16LE(end + 10); i++) {
    const length = bytes.readUInt16LE(at + 28);
    names.push(bytes.subarray(at + 46, at + 46 + length).toString('utf8'));
    at += 46 + length;
  }
  return names;
}

test('the export saves the report and starts an archive', async ({ page }) => {
  await mockApi(page, 'admin');
  await page.goto('/contests/1/report');
  await expect(
    page.getByRole('region', { name: 'Verdicts by problem' }),
  ).toContainText('Dates on a very long');

  const download = page.waitForEvent('download');
  await page.getByRole('button', { name: 'Export report and archive' }).click();
  const file = await download;
  expect(file.suggestedFilename()).toBe('contest-1-report.zip');
  // This contest's type shows no scoreboard, so there is no ranking to save.
  expect(zipNames(await readFile((await file.path())!))).toEqual([
    'summary.csv',
    'verdicts.csv',
    'submissions-over-time.csv',
    'submissions-over-time.svg',
    'submissions-over-time.png',
  ]);
  await expect(page.getByText('Archive started.')).toBeVisible();
  await expect(
    page.getByRole('link', { name: 'Follow it in Archives' }),
  ).toHaveAttribute('href', '/admin/archives');
});

test('a contestant cannot open the report', async ({ page }) => {
  await mockApi(page, 'contestant');
  await page.goto('/contests/1/report');
  await expect(page.getByRole('button', { name: /Export report/ })).toHaveCount(
    0,
  );
});

// Counts that leave someone out, and submissions with no verdict yet, are
// said to be what they are: never read as missing people or as failures.
test('the report says who it leaves out and what is still being judged', async ({
  page,
}) => {
  await mockApi(page, 'admin');
  const [first, ...rest] = REPORT.timeline.buckets;
  await page.route('**/api/v1/contests/1/report', (route) =>
    route.fulfill({
      json: {
        ...REPORT,
        timeline: {
          ...REPORT.timeline,
          buckets: [{ ...first, pending: 4 }, ...rest],
        },
      },
    }),
  );
  await page.goto('/contests/1/report');
  await expect(
    page.getByText('2 disqualified contestants are left out of every number.'),
  ).toBeVisible();
  await expect(page.locator('figcaption')).toContainText('Judging');

  const table = page.getByRole('region', { name: 'Verdicts by problem' });
  const sum = (pick: (p: (typeof REPORT.problems)[number]) => number) =>
    REPORT.problems.reduce((n, p) => n + pick(p), 0);
  await expect(table.getByRole('row', { name: /^Total/ })).toContainText(
    `${sum((p) => p.solved_users)} / ${sum((p) => p.attempted_users)}`,
  );
});
