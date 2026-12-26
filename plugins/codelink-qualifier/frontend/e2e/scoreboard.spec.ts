import { expect, mockApi, test } from '../../../../packages/web/e2e/api';
import { listedPage } from '../../../../packages/web/e2e/listed';
import { checkPage } from '../../../../packages/web/e2e/page-check';
import { openScoreboardContest } from '../../../../packages/web/e2e/scoreboard-checks';
import { makeStandings, STANDINGS_PATH } from './routes';

const served = {
  plugins: ['codelink-qualifier'],
  contestType: 'codelink-qualifier',
};

for (const theme of ['light', 'dark']) {
  test(`contestant /contests/1/rankings (${theme})`, async ({ page }, info) => {
    await checkPage(page, info, {
      viewer: 'contestant',
      path: '/contests/1/rankings',
      theme,
      served,
    });
  });
}

test('a guest reads the board of a contest that publishes its results', async ({
  page,
}, info) => {
  await checkPage(page, info, {
    viewer: 'guest',
    path: '/public/contests/1/ranking',
    theme: 'light',
    served,
  });
  await expect(page.getByRole('rowheader', { name: 'Alice' })).toBeVisible();
  // They may not open the problems, so none is offered.
  await expect(page.locator('a[href*="/problems/"]')).toHaveCount(0);
});

test('the board draws the provisional cut line under the last place held', async ({
  page,
}) => {
  await openScoreboardContest(page, 'codelink-qualifier');
  await page.goto('/contests/1/rankings');
  await expect(page.getByRole('columnheader', { name: 'Rank' })).toBeVisible();
  const rows = page.locator('tbody tr');
  await expect(rows).toHaveCount(4);
  await expect(rows.nth(1)).toContainText('Bob');
  await expect(rows.nth(2)).toContainText('Provisional cut');
  await expect(rows.nth(3)).toContainText('Carol');
  await expect(page.getByText('system error')).toHaveCount(0);
});

test('the board says that a system error leaves it unsettled', async ({
  page,
}) => {
  await mockApi(page, 'contestant', {
    ...served,
    pluginRoutes: [
      [
        'GET',
        STANDINGS_PATH,
        (url) => listedPage(makeStandings({ system_errors: 1 }), url),
      ],
    ],
  });
  await page.goto('/contests/1/rankings');
  await expect(
    page.getByText('Submissions with a system error: 1.'),
  ).toBeVisible();
});
