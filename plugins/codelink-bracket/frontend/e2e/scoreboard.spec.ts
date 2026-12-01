import { expect, runClockUntil, test } from '../../../../packages/web/e2e/api';
import { checkPage } from '../../../../packages/web/e2e/page-check';
import {
  exportButton,
  openScoreboardContest,
  UNAVAILABLE,
} from '../../../../packages/web/e2e/scoreboard-checks';

for (const viewer of ['admin', 'contestant'] as const) {
  for (const theme of ['light', 'dark']) {
    test(`${viewer} /contests/1/rankings (${theme})`, async ({
      page,
    }, info) => {
      await checkPage(page, info, {
        viewer,
        path: '/contests/1/rankings',
        theme,
        served: {
          plugins: ['codelink-bracket'],
          contestType: 'codelink-bracket',
        },
      });
    });
  }
}

test('a bracket whose refreshes fail keeps the bracket and says it is not current', async ({
  page,
}) => {
  await openScoreboardContest(page, 'codelink-bracket');
  await page.goto('/contests/1/rankings');
  const bracket = page.getByText('The bracket has not been set up yet.');
  await expect(bracket).toBeVisible();

  await page.route(
    '**/api/v1/p/codelink-bracket/api/plugins/codelink-bracket/contests/1/bracket',
    (route) => route.fulfill(UNAVAILABLE),
  );
  await runClockUntil(page, () =>
    expect(page.getByText('Could not refresh')).toBeVisible({ timeout: 500 }),
  );
  await expect(bracket).toBeVisible();
});

test('a bracket publishes no table, so the page offers no export', async ({
  page,
}) => {
  await openScoreboardContest(page, 'codelink-bracket');
  await page.goto('/contests/1/rankings');
  await expect(
    page.getByText('The bracket has not been set up yet.'),
  ).toBeVisible();
  await expect(exportButton(page)).toHaveCount(0);
});
