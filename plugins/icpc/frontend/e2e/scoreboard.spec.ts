import {
  expect,
  mockApi,
  runClockUntil,
  test,
} from '../../../../packages/web/e2e/api';
import { checkPage } from '../../../../packages/web/e2e/page-check';
import {
  openScoreboardContest,
  scoreboardChecks,
  UNAVAILABLE,
} from '../../../../packages/web/e2e/scoreboard-checks';
import { STANDINGS } from './routes';

// The ICPC scoreboard and contest card say when they cannot load or
// refresh: a failed call never reads as "this contest has no scoreboard".

const NO_SCOREBOARD = 'This contest has no scoreboard to show.';
const ICPC = '**/api/v1/p/icpc/api/plugins/icpc/contests/1';

scoreboardChecks({
  plugin: 'icpc',
  board: `${ICPC}/standings?**`,
  live: STANDINGS,
  // Real values in their own columns: username and display name apart,
  // numbers as numbers, each problem's attempts and solve time.
  exported: [
    'Rank,Username,Display name,Solved,Penalty,A attempts,A time (min),B attempts,B time (min),C attempts,C time (min)',
    '1,alice,Alice,1,23,2,3,3,,1,',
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
        served: { plugins: ['icpc'], contestType: 'icpc' },
      });
    });
  }
}

// The public ranking: a signed-out visitor sees the board of a contest that
// publishes its results, without the app's contest pages.
for (const theme of ['light', 'dark']) {
  test(`guest /public/contests/1/ranking (${theme})`, async ({
    page,
  }, info) => {
    await checkPage(page, info, {
      viewer: 'guest',
      path: '/public/contests/1/ranking',
      theme,
      served: { plugins: ['icpc'], contestType: 'icpc' },
    });
  });
}

test('a signed-out visitor reads a public ranking', async ({ page }) => {
  await mockApi(page, 'guest', { plugins: ['icpc'], contestType: 'icpc' });
  await page.goto('/public/contests/1/ranking');
  await expect(
    page.getByRole('heading', { name: 'Spring Training Contest 2026' }),
  ).toBeVisible();
  await expect(page.getByRole('cell', { name: 'Alice' })).toBeVisible();
  await expect(page.getByText(NO_SCOREBOARD)).toHaveCount(0);
});

test("the board counts each problem's solved and attempted teams", async ({
  page,
}) => {
  await openScoreboardContest(page, 'icpc');
  await page.goto('/contests/1/rankings');
  const summary = page.getByRole('row', { name: /Accepted \/ Attempted/ });
  await expect(summary).toBeVisible();
  await expect(summary.getByRole('cell')).toHaveText(['1/1', '0/1', '0/1']);
  await expect(
    summary.getByTitle('A: 1 teams accepted, 1 teams attempted'),
  ).toBeVisible();
});

test('a board without problem counts draws no summary row', async ({
  page,
}) => {
  await openScoreboardContest(page, 'icpc');
  // A server from before the counts: the board answers without them.
  await page.route(`${ICPC}/standings?**`, async (route) => {
    const body = (await STANDINGS[2](
      new URL(route.request().url()),
      'contestant',
      [],
      {},
    )) as Record<string, unknown>;
    delete body.problem_stats;
    await route.fulfill({ json: body });
  });
  await page.goto('/contests/1/rankings');
  await expect(page.getByRole('cell', { name: 'Alice' })).toBeVisible();
  await expect(
    page.getByRole('row', { name: /Accepted \/ Attempted/ }),
  ).toHaveCount(0);
});

test('a contest whose results are not public says so', async ({ page }) => {
  await mockApi(page, 'guest', { plugins: ['icpc'], contestType: 'icpc' });
  await page.goto('/public/contests/2/ranking');
  await expect(
    page.getByText("This contest's results are not public."),
  ).toBeVisible();
});

test('a scoreboard whose contest info fails still shows the board', async ({
  page,
}) => {
  await openScoreboardContest(page, 'icpc');
  await page.route(`${ICPC}/info`, (route) => route.fulfill(UNAVAILABLE));
  await page.goto('/contests/1/rankings');
  await expect(page.getByRole('cell', { name: 'Alice' })).toBeVisible();
  await expect(page.getByText(NO_SCOREBOARD)).toHaveCount(0);
});

test('a scoreboard that cannot load says so, with a retry', async ({
  page,
}) => {
  await openScoreboardContest(page, 'icpc');
  await page.route(`${ICPC}/standings?**`, (route) =>
    route.fulfill(UNAVAILABLE),
  );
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
  await openScoreboardContest(page, 'icpc');
  await page.route(`${ICPC}/info`, (route) => route.fulfill(UNAVAILABLE));
  await page.goto('/contests/1');
  await runClockUntil(page, () =>
    expect(
      page.getByRole('button', { name: 'Retry', exact: true }),
    ).toBeVisible({
      timeout: 500,
    }),
  );
});
