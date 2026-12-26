import {
  expect,
  type Page,
  runClockUntil,
  test,
} from '../../../../packages/web/e2e/api';
import { listedPage } from '../../../../packages/web/e2e/listed';
import { liveViewChecks } from '../../../../packages/web/e2e/live';
import { checkPage } from '../../../../packages/web/e2e/page-check';
import {
  openScoreboardContest,
  scoreboardChecks,
  UNAVAILABLE,
} from '../../../../packages/web/e2e/scoreboard-checks';
import type {
  ContestInfo,
  ScoreboardView,
  TokenStatus,
} from '../src/contract.gen';
import { BOARD, INFO, ROUTES, SCOREBOARD } from './routes';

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

/** Opens the rankings of a contest whose board answers `board`. */
async function openBoard(page: Page, board: Partial<ScoreboardView>) {
  await openScoreboardContest(page, 'ioi');
  await page.route(`${IOI}/scoreboard?**`, (route) =>
    route.fulfill({
      json: listedPage(
        { ...BOARD, ...board },
        new URL(route.request().url()),
        'rankings',
      ),
    }),
  );
  await page.goto('/contests/1/rankings');
}

test('an ended board says it is final only once everything is judged', async ({
  page,
}) => {
  await openBoard(page, { phase: 'after', live: true });
  await expect(page.getByText('Contest ended, still judging')).toBeVisible();
  await expect(page.getByText('Final standings')).toHaveCount(0);
  await openBoard(page, { phase: 'after', live: false });
  await expect(page.getByText('Final standings')).toBeVisible();
});

test('a board leaves an untried cell blank and shows the seconds that break ties', async ({
  page,
}) => {
  const [alice] = BOARD.rankings;
  const bob = { user_id: 3, username: 'bob', display_name: 'Bob' };
  await openBoard(page, {
    scoreboard_tiebreaker: 'sum_score_time',
    rankings: [
      { ...alice, total_time_seconds: 3_909 },
      {
        ...alice,
        ...bob,
        rank: 2,
        total_score: 0,
        total_time_seconds: 0,
        problems: [{ problem_id: 1, score: 0, max_score: 100, tried: false }],
      },
    ],
  });
  await expect(page.getByRole('row', { name: /Alice/ })).toContainText(
    '1:05:09',
  );
  // Rank, name, problem C, time, total.
  await expect(
    page.getByRole('row', { name: /Bob/ }).getByRole('cell'),
  ).toHaveText(['2', 'Bob', '', '0:00:00', '0']);
});

test('a board without scores says when they show', async ({ page }) => {
  const [alice] = BOARD.rankings;
  await openBoard(page, {
    feedback_level: 'none',
    scoreboard_visibility: 'admins_only',
    full_board: false,
    rankings: [
      {
        rank: null,
        user_id: alice.user_id,
        username: alice.username,
        display_name: alice.display_name,
      },
    ],
  });
  await expect(
    page.getByText('Scores are hidden until the contest ends.'),
  ).toBeVisible();
  await expect(page.getByText(/Only your scores/)).toHaveCount(0);
});

test('a contest without tokens explains its rules without them', async ({
  page,
}) => {
  await openScoreboardContest(page, 'ioi');
  await page.route(`${IOI}/info`, (route) =>
    route.fulfill({
      json: { ...INFO, feedback_level: 'total_only' } satisfies ContestInfo,
    }),
  );
  await page.goto('/contests/1');
  await expect(
    page.getByText('Total score only', { exact: true }),
  ).toBeVisible();
  // How a problem is scored reads without a pointer to hover with.
  await expect(
    page.getByText(/your best score across all submissions/),
  ).toBeVisible();
});

// A submission takes a token as soon as it is judged.
liveViewChecks([
  {
    name: 'the token panel',
    viewer: 'contestant',
    path: '/contests/1/problems/1?tab=coding',
    served: {
      plugins: ['ioi'],
      contestType: 'ioi',
      pluginRoutes: [
        [
          'GET',
          /^\/p\/ioi\/api\/plugins\/ioi\/contests\/1\/info$/,
          () => ({ ...INFO, token_mode: 'fixed_budget' }) satisfies ContestInfo,
        ],
        [
          'GET',
          /^\/p\/ioi\/api\/plugins\/ioi\/contests\/1\/token-status$/,
          () =>
            ({
              mode: 'fixed_budget',
              available: 1,
              used: 0,
              total: 1,
              next_regen_at: null,
              tokened_submission_ids: [],
              usable_submissions: [],
            }) satisfies TokenStatus,
        ],
        ...ROUTES,
      ],
    },
    reads: /^\/p\/ioi\/api\/plugins\/ioi\/contests\/1\/token-status$/,
    change: { topic: 'submission', contest: 1, subject: 9 },
    pollsWithinMs: 80_000,
    spreadMs: 0,
  },
]);
