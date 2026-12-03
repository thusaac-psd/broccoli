import { expect, runClockUntil, test } from '../../../../packages/web/e2e/api';
import { checkPage } from '../../../../packages/web/e2e/page-check';
import {
  openScoreboardContest,
  scoreboardChecks,
  UNAVAILABLE,
} from '../../../../packages/web/e2e/scoreboard-checks';
import { SCOREBOARD } from './routes';

// The IOI scoreboard and contest card say when they cannot load or
// refresh: a failed call never reads as "this contest has no scoreboard".

const NO_SCOREBOARD = 'This contest has no scoreboard to show.';
const IOI = '**/api/v1/p/ioi/api/plugins/ioi/contests/1';

scoreboardChecks({
  plugin: 'ioi',
  board: `${IOI}/scoreboard?**`,
  live: SCOREBOARD,
  exported: [
    'Rank,Username,Display name,Total score,Total time (s),C score',
    '1,alice,Alice,40,600,40',
  ],
});

for (const viewer of ['admin', 'contestant'] as const) {
  for (const theme of ['light', 'dark']) {
    test(`${viewer} /contests/1/rankings (${theme})`, async ({
      page,
    }, info) => {
      await checkPage(page, info, {
        viewer,
        path: '/contests/1/rankings',
        theme,
        served: { plugins: ['ioi'], contestType: 'ioi' },
      });
    });
  }
}

test('a scoreboard names its columns as the contest labels its problems', async ({
  page,
}) => {
  await openScoreboardContest(page, 'ioi');
  await page.goto('/contests/1/rankings');
  await expect(
    page.getByRole('columnheader', { name: 'C', exact: true }),
  ).toBeVisible();
  await expect(
    page.getByRole('columnheader', { name: 'A', exact: true }),
  ).toHaveCount(0);
});

test('a scoreboard that cannot load says so, with a retry', async ({
  page,
}) => {
  await openScoreboardContest(page, 'ioi');
  await page.route(`${IOI}/**`, (route) => route.fulfill(UNAVAILABLE));
  await page.goto('/contests/1/rankings');
  await runClockUntil(page, () =>
    expect(
      page.getByRole('button', { name: 'Retry', exact: true }),
    ).toBeVisible({
      timeout: 500,
    }),
  );
  await expect(page.getByText(NO_SCOREBOARD)).toHaveCount(0);
});

test('the contest card whose info cannot load says so, with a retry', async ({
  page,
}) => {
  await openScoreboardContest(page, 'ioi');
  await page.route(`${IOI}/info`, (route) => route.fulfill(UNAVAILABLE));
  await page.goto('/contests/1');
  await runClockUntil(page, () =>
    expect(
      page.getByRole('button', { name: 'Retry', exact: true }),
    ).toBeVisible({
      timeout: 500,
    }),
  );
});
