import {
  expect,
  mockApi,
  NOW,
  type Page,
  test,
  type Viewer,
} from '../../../../packages/web/e2e/api';
import { checkPage } from '../../../../packages/web/e2e/page-check';
import {
  makeBracket,
  makeGame,
  makeMatch,
} from '../src/lib/fixtures.test-util.ts';
import type { BracketResponse } from '../src/types';

// What players and guests are told of the bracket: their next match and the
// schedule, what they may rank, the way back from a problem that is closed.

const BRACKET =
  /^\/p\/codelink-bracket\/api\/plugins\/codelink-bracket\/contests\/1\/bracket$/;
const MATCH =
  /^\/p\/codelink-bracket\/api\/plugins\/codelink-bracket\/contests\/1\/matches\/1$/;

const MINUTE = 60_000;
const now = new Date(NOW).getTime();

const stage = (
  round: number,
  overrides: Partial<BracketResponse['stages'][number]> = {},
): BracketResponse['stages'][number] => ({
  round,
  phase: 'scheduled',
  start_at_ms: now + round * 30 * MINUTE,
  ordering_deadline_ms: null,
  starts_at_ms: now + round * 30 * MINUTE + 3.5 * MINUTE,
  match_count: 2 / round,
  decided_count: 0,
  ...overrides,
});

/** Four players; alice (user 2) meets bob. */
const bracket = (overrides: Partial<BracketResponse>): BracketResponse => ({
  ...makeBracket(),
  player_count: 4,
  total_matches: 3,
  seeds: ['alice', 'bob', 'carol', 'dave'].map((name, i) => ({
    user_id: i + 2,
    name,
  })),
  stages: [stage(1), stage(2)],
  ...overrides,
});

const match = (overrides: Parameters<typeof makeMatch>[0]) =>
  makeMatch({ id: 1, stage_count: 2, player_a: 2, player_b: 3, ...overrides });

async function open(
  page: Page,
  viewer: Viewer,
  path: string,
  snapshot: BracketResponse,
) {
  await mockApi(page, viewer, {
    plugins: ['codelink-bracket'],
    contestType: 'codelink-bracket',
    pluginRoutes: [
      ['GET', BRACKET, () => snapshot],
      ['GET', MATCH, () => snapshot.matches[0]],
    ],
  });
  await page.goto(path);
}

test('the contest page with the schedule passes the page checks', async ({
  page,
}, info) => {
  await checkPage(page, info, {
    viewer: 'contestant',
    path: '/contests/1',
    theme: 'light',
    served: {
      plugins: ['codelink-bracket'],
      contestType: 'codelink-bracket',
      pluginRoutes: [['GET', BRACKET, () => bracket({})]],
    },
  });
});

test('a guest reads the bracket of a contest that publishes its results', async ({
  page,
}, info) => {
  await checkPage(page, info, {
    viewer: 'guest',
    path: '/public/contests/1/ranking',
    theme: 'light',
    served: {
      plugins: ['codelink-bracket'],
      contestType: 'codelink-bracket',
    },
  });
});

test('before the first stage a player sees whom they meet, when, and the schedule', async ({
  page,
}) => {
  await open(page, 'contestant', '/contests/1', bracket({}));
  const first = page.locator('section', { hasText: 'Your first match' });
  await expect(first).toContainText('vs bob');
  await expect(first).toContainText('Starts in 30:00');
  await expect(page.getByRole('row', { name: /Semifinals/ })).toBeVisible();

  await page.goto('/contests/1/rankings');
  await expect(page.getByText('carol')).toBeVisible();
});

test('a player who advanced sees when the next stage starts, or that it is to be rescheduled', async ({
  page,
}) => {
  const matches = [match({ state: 'decided', winner: 2, score_a: 2 })];
  await open(page, 'contestant', '/contests/1', bracket({ matches }));
  await expect(page.getByText('Starts in 1:00:00')).toBeVisible();

  await open(
    page,
    'contestant',
    '/contests/1',
    bracket({
      matches,
      stages: [
        stage(1, { phase: 'complete' }),
        stage(2, { phase: 'awaiting_reschedule', start_at_ms: now - MINUTE }),
      ],
    }),
  );
  await expect(
    page.getByText('staff will set a new start time', { exact: false }).first(),
  ).toBeVisible();
});

test('a ranking says that it is not submitted, and which changes are not', async ({
  page,
}) => {
  const ordering = match({ viewer_problem_ids: [201, 202, 203] });
  await open(
    page,
    'contestant',
    '/contests/1',
    bracket({ matches: [ordering] }),
  );
  await expect(page.getByText('Not submitted yet.')).toBeVisible();

  await open(
    page,
    'contestant',
    '/contests/1',
    bracket({
      matches: [
        {
          ...ordering,
          order_b: [201, 202, 203],
          ordering_deadline_ms: now + MINUTE,
        },
      ],
    }),
  );
  await expect(page.getByText('Your order is saved.')).toBeVisible();
  await expect(
    page.getByRole('button', { name: 'Update ranking' }),
  ).toBeDisabled();
  await page.getByRole('button', { name: 'Move down' }).first().click();
  await expect(
    page.getByText('Your latest changes are not submitted.'),
  ).toBeVisible();
  await expect(
    page.getByRole('button', { name: 'Update ranking' }),
  ).toBeEnabled();
});

test('a problem that is not open to a player shows the way to the one that is', async ({
  page,
}) => {
  const playing = match({
    state: 'in_progress',
    order_a: [2, 102, 103],
    current_xiaoju_index: 0,
    current_xiaoju_deadline_ms: now + 10 * MINUTE,
    current_game_cutoff_ms: now + 5 * MINUTE,
    games: [makeGame({ problem_a: 2 })],
    viewer_problem_ids: [2],
  });
  await open(
    page,
    'contestant',
    '/contests/1/problems/1',
    bracket({ matches: [playing] }),
  );
  const back = page.getByRole('link', { name: 'Open problem' });
  await expect(back).toHaveAttribute('href', '/contests/1/problems/2');
  // The contest ends before the game's own deadline.
  await expect(page.getByText('5:00 left').first()).toBeVisible();
});

test('a player is told that staff decide their match, not what staff should do', async ({
  page,
}) => {
  await open(
    page,
    'contestant',
    '/contests/1/rankings',
    bracket({ matches: [match({ state: 'needs_adjudication' })] }),
  );
  await page.getByText('bob', { exact: true }).click();
  await expect(page.getByRole('dialog')).toContainText(
    'Staff are deciding this match.',
  );
});

test('staff may award a match that has not started', async ({ page }) => {
  await open(
    page,
    'admin',
    '/contests/1/rankings',
    bracket({ matches: [match({ state: 'ordering' })] }),
  );
  await page.getByText('alice').first().click();
  await expect(
    page.getByRole('dialog').getByRole('button', { name: 'Award to alice' }),
  ).toBeVisible();
});

test("a stage's ranking opening is announced to a seeded player", async ({
  page,
}) => {
  // The stream: the schedule first, then the match, once the page asks.
  await page.addInitScript(
    (snapshots) => {
      const fetch = window.fetch.bind(window);
      window.fetch = (input, init) => {
        const url = String(input instanceof Request ? input.url : input);
        const accept = new Headers(init?.headers).get('Accept');
        if (accept !== 'text/event-stream' || !url.includes('/bracket'))
          return fetch(input, init);
        const encoder = new TextEncoder();
        const event = (snapshot: unknown) =>
          encoder.encode(
            `event: snapshot\ndata: ${JSON.stringify(snapshot)}\n\n`,
          );
        const body = new ReadableStream<Uint8Array>({
          start(controller) {
            controller.enqueue(event(snapshots[0]));
            window.addEventListener('open-ranking', () =>
              controller.enqueue(event(snapshots[1])),
            );
          },
        });
        return Promise.resolve(
          new Response(body, {
            headers: { 'content-type': 'text/event-stream' },
          }),
        );
      };
    },
    [
      bracket({}),
      bracket({
        matches: [match({ ordering_deadline_ms: now + 3 * MINUTE })],
      }),
    ],
  );
  await open(page, 'contestant', '/contests/1/rankings', bracket({}));
  await expect(page.getByRole('complementary')).toBeVisible();
  await expect(page.getByText('Connecting to game reminders…')).toHaveCount(0);
  await page.evaluate(() => window.dispatchEvent(new Event('open-ranking')));
  await expect(page.getByText('Problem ranking is open')).toBeVisible();
  await page.getByRole('button', { name: 'Rank problems' }).click();
  await expect(page).toHaveURL(/\/contests\/1$/);
});
