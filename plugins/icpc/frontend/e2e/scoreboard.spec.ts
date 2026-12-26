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
    'Rank,Username,Display name,School,Members,Solved,Penalty,A attempts,A time (min),B attempts,B time (min),C attempts,C time (min)',
    '1,alice,Alice,,,1,23,2,3,3,,1,',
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

type Row = StandingsView['rows'][number];
type Board = StandingsView & { rows: Row[]; pinned: Row | null };

/** Serves the mocked board as `change` leaves it. */
async function boardAs(page: Page, change: (board: Board) => void) {
  await page.route(`${ICPC}/standings?**`, async (route) => {
    const body = (await STANDINGS[2](
      new URL(route.request().url()),
      'contestant',
      [],
      {},
      askedBy(route.request()),
    )) as Board;
    change(body);
    await route.fulfill({ json: body });
  });
}

// The board's rows with Alice's members and the tries flag, as the server
// sends them to an organizer or to the external ranklist.
const boardWithTeams = (page: Page, triesShown: boolean) =>
  boardAs(page, (board) => {
    board.rows[0].members = ['Ann Lee', 'Bo Chen'];
    board.rows[0].organization = 'Tsinghua University';
    board.tries_shown = triesShown;
  });

const rankCell = (page: Page, name: string) =>
  page.getByRole('row', { name }).getByRole('cell').first().locator('span');

test('the first ranks stand out only once their teams have solved', async ({
  page,
}) => {
  await openScoreboardContest(page, 'icpc');
  let solved = 0;
  await boardAs(page, (board) => {
    board.rows[0].solved = solved;
  });
  await page.goto('/contests/1/rankings');
  await expect(rankCell(page, 'Alice')).toHaveText('1');
  await expect(rankCell(page, 'Alice')).not.toHaveClass(/rounded-full/);
  solved = 1;
  await page.getByRole('button', { name: 'Refresh', exact: true }).click();
  await expect(rankCell(page, 'Alice')).toHaveClass(/rounded-full/);
});

test('a first solve is named, and the letters link the problems', async ({
  page,
}) => {
  await openScoreboardContest(page, 'icpc');
  await page.goto('/contests/1/rankings');
  await expect(
    page.getByRole('cell', { name: '+2 3 First solve' }),
  ).toBeVisible();
  const letter = page.getByRole('link', { name: 'A', exact: true });
  await expect(letter).toHaveAttribute('title', 'Warm Up');
  await expect(letter).toHaveAttribute('href', '/contests/1/problems/1');
});

test('a visitor who may not open the problems reads their letters', async ({
  page,
}) => {
  await mockApi(page, 'guest', { plugins: ['icpc'], contestType: 'icpc' });
  await page.goto('/public/contests/1/ranking');
  await expect(
    page.getByRole('columnheader', { name: 'A', exact: true }),
  ).toBeVisible();
  await expect(page.getByRole('link', { name: 'A', exact: true })).toHaveCount(
    0,
  );
});

test('a board frozen past the end says so, and keeps its refresh switch', async ({
  page,
}) => {
  await openScoreboardContest(page, 'icpc');
  let phase: StandingsView['phase'] = 'during';
  let pinned = true;
  await boardAs(page, (board) => {
    board.phase = phase;
    board.frozen = true;
    board.frozen_since_ms = Date.parse('2026-06-01T13:00:00Z');
    board.pinned = pinned ? board.rows[0] : null;
  });
  await page.goto('/contests/1/rankings');
  await expect(
    page.getByText(/^Board frozen since .*Submissions/),
  ).toBeVisible();
  const refresh = page.getByRole('button', { name: 'Refresh', exact: true });
  await page.getByRole('switch', { name: 'Auto-refresh' }).click();
  phase = 'after';
  await refresh.click();
  await expect(page.getByText('Finished · Frozen')).toBeVisible();
  await expect(page.getByText(/^The contest is over.*Your own/)).toBeVisible();
  await expect(
    page.getByRole('switch', { name: 'Auto-refresh' }),
  ).toBeVisible();
  // Someone not on the board has no results to look up.
  pinned = false;
  await refresh.click();
  await expect(page.getByText(/show as pending/)).toBeVisible();
  await expect(page.getByText(/Your own results/)).toHaveCount(0);
});

test('a board of the viewer alone says so', async ({ page }) => {
  await openScoreboardContest(page, 'icpc');
  await boardAs(page, (board) => {
    board.full_board = false;
    board.problem_stats = null;
    board.rows[0].rank = null;
  });
  await page.goto('/contests/1/rankings');
  await expect(
    page.getByText('Only your own row is shown until the contest ends.'),
  ).toBeVisible();
});

test('a long board keeps its letters, ranks and teams in view', async ({
  page,
}) => {
  await openScoreboardContest(page, 'icpc');
  await boardAs(page, (board) => {
    const [alice] = board.rows;
    const labels = [...'ABCDEFGHIJKLM'];
    board.problem_labels = labels;
    board.problems = null;
    board.rows = Array.from({ length: 50 }, (_, i) => ({
      ...alice,
      rank: i + 1,
      user_id: 100 + i,
      username: `team${i + 1}`,
      display_name: `Team ${i + 1}`,
    }));
  });
  await page.goto('/contests/1/rankings');
  const board = page.getByRole('region', { name: 'Scoreboard' });
  await expect(board).toBeVisible();
  await board.evaluate((el) => {
    el.scrollIntoView();
    el.scrollTo(el.scrollWidth, el.scrollHeight);
  });
  await expect(
    page.getByRole('columnheader', { name: 'M', exact: true }),
  ).toBeInViewport({ ratio: 0.9 });
  const last = page.getByRole('row', { name: 'Team 50' }).getByRole('cell');
  await expect(last.nth(0)).toBeInViewport({ ratio: 0.9 });
  await expect(last.nth(1)).toBeInViewport({ ratio: 0.9 });
});

test("a team's name opens its school, members, rank, solved and penalty", async ({
  page,
}, info) => {
  await openScoreboardContest(page, 'icpc');
  await boardWithTeams(page, false);
  await page.goto('/contests/1/rankings');
  // Beside the name where there is room; a phone has it in the dialog.
  const school = page.getByRole('table').getByText('Tsinghua University');
  await expect(school).toBeVisible({ visible: info.project.name !== 'phone' });
  await page
    .getByRole('table')
    .getByRole('button', { name: 'Alice', exact: true })
    .click();
  const dialog = page.getByRole('dialog');
  await expect(dialog.getByRole('heading', { name: 'Alice' })).toBeVisible();
  await expect(dialog.getByText(/Tsinghua University/)).toBeVisible();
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
              frozen_since_ms: null,
              revealed: false,
              can_reveal: false,
              contestants_frozen_since_ms: null,
              tries_shown: false,
              penalty_minutes: 20,
              problem_labels: labels,
              problems: null,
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
