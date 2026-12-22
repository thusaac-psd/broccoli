import {
  expect,
  mockApi,
  type Page,
  runClockUntil,
  test,
} from '../../../../packages/web/e2e/api';
import { listedPage } from '../../../../packages/web/e2e/listed';
import { checkPage } from '../../../../packages/web/e2e/page-check';
import {
  openScoreboardContest,
  scoreboardChecks,
  UNAVAILABLE,
} from '../../../../packages/web/e2e/scoreboard-checks';
import { askedBy } from '../../../../packages/web/e2e/viewers';
import type { StandingsView, TeamAttempts } from '../src/contract.gen';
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
    'Rank,Username,Display name,Members,Solved,Penalty,A attempts,A time (min),B attempts,B time (min),C attempts,C time (min)',
    '1,alice,Alice,,1,23,2,3,3,,1,',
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
  // A board that does not hold every team counts none.
  await page.route(`${ICPC}/standings?**`, async (route) => {
    const body = (await STANDINGS[2](
      new URL(route.request().url()),
      'contestant',
      [],
      {},
      askedBy(route.request()),
    )) as Record<string, unknown>;
    body.problem_stats = null;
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

// The board's rows with Alice's members and the tries flag, as the server
// sends them to an organizer or to the external ranklist.
async function boardWithTeams(page: Page, triesShown: boolean) {
  await page.route(`${ICPC}/standings?**`, async (route) => {
    const body = (await STANDINGS[2](
      new URL(route.request().url()),
      'contestant',
      [],
      {},
      askedBy(route.request()),
    )) as { rows: Record<string, unknown>[] } & Record<string, unknown>;
    body.rows[0].members = ['Ann Lee', 'Bo Chen'];
    body.tries_shown = triesShown;
    await route.fulfill({ json: body });
  });
}

test("a team's name opens its members, rank, solved and penalty", async ({
  page,
}) => {
  await openScoreboardContest(page, 'icpc');
  await boardWithTeams(page, false);
  await page.goto('/contests/1/rankings');
  await page
    .getByRole('table')
    .getByRole('button', { name: 'Alice', exact: true })
    .click();
  const dialog = page.getByRole('dialog');
  await expect(dialog.getByRole('heading', { name: 'Alice' })).toBeVisible();
  await expect(dialog.getByText('Ann Lee')).toBeVisible();
  await expect(dialog.getByText('Bo Chen')).toBeVisible();
  await expect(dialog.getByText('23', { exact: true })).toBeVisible();
});

test('a cell does not open while the board hides its tries', async ({
  page,
}) => {
  await openScoreboardContest(page, 'icpc');
  await boardWithTeams(page, false);
  await page.goto('/contests/1/rankings');
  await expect(page.getByRole('cell', { name: 'Alice' })).toBeVisible();
  await expect(page.getByRole('button', { name: /Alice.*A/ })).toHaveCount(0);
});

test('a cell opens its tries when the board shows them', async ({ page }) => {
  await openScoreboardContest(page, 'icpc');
  await boardWithTeams(page, true);
  await page.route(`${ICPC}/attempts/2/A`, (route) =>
    route.fulfill({
      json: {
        user_id: 2,
        username: 'alice',
        display_name: 'Alice',
        members: ['Ann Lee', 'Bo Chen'],
        label: 'A',
        frozen: false,
        penalty_minutes: 20,
        attempts: [
          {
            minute: 1,
            result: 'rejected',
            verdict: 'WrongAnswer',
            counts: true,
          },
          { minute: 3, result: 'accepted', verdict: 'Accepted', counts: true },
        ],
      } satisfies TeamAttempts,
    }),
  );
  await page.goto('/contests/1/rankings');
  await page.getByRole('button', { name: /Alice.*A/ }).click();
  const dialog = page.getByRole('dialog');
  await expect(dialog.getByRole('listitem')).toHaveCount(2);
  await expect(dialog.getByText(/Wrong/)).toBeVisible();
  await expect(dialog.getByText('Accepted', { exact: true })).toBeVisible();
});

// A thirteen-problem set is a usual one, and a laptop shows all of it.
test('thirteen problems fit a 1280px window, in rows of one height', async ({
  page,
}, info) => {
  test.skip(info.project.name === 'phone', 'a phone scrolls the board');
  await page.setViewportSize({ width: 1280, height: 800 });
  const labels = [...'ABCDEFGHIJKLM'];
  const every = <T>(value: (i: number) => T) =>
    Object.fromEntries(labels.map((label, i) => [label, value(i)]));
  await mockApi(page, 'contestant', {
    plugins: ['icpc'],
    contestType: 'icpc',
    pluginRoutes: [
      [
        'GET',
        /^\/p\/icpc\/api\/plugins\/icpc\/contests\/1\/standings$/,
        (url) =>
          listedPage(
            {
              phase: 'during',
              live: true,
              frozen: false,
              revealed: false,
              can_reveal: false,
              contestants_frozen_since_ms: null,
              tries_shown: false,
              penalty_minutes: 20,
              problem_labels: labels,
              full_board: true,
              problem_stats: every(() => ({ solved: 185, attempted: 201 })),
              rows: ['Alice', 'A Team With A Rather Long Name Of Its Own'].map(
                (name, r) => ({
                  rank: r + 1,
                  user_id: r + 2,
                  username: `team${r}`,
                  display_name: name,
                  solved: 12,
                  penalty: 1234,
                  problems: every((i) =>
                    r === 1 && i === 5
                      ? { attempts: 13, solved: false, pending: 2 }
                      : { attempts: 3, solved: true, time: 288, penalty: 328 },
                  ),
                }),
              ),
            } satisfies StandingsView,
            url,
          ),
      ],
    ],
  });
  await page.goto('/contests/1/rankings');
  const rows = page.locator('tbody tr').filter({ hasText: '1234' });
  await expect(rows).toHaveCount(2);
  await expect(
    page.getByRole('columnheader', { name: 'M', exact: true }),
  ).toBeInViewport({ ratio: 1 });
  const heights = await rows.evaluateAll((all) =>
    all.map((row) => Math.round(row.getBoundingClientRect().height)),
  );
  expect(heights[0]).toBe(heights[1]);
});
