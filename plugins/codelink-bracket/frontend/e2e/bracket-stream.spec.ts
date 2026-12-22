import {
  cursorPage,
  expect,
  mockApi,
  NOW,
  submission,
  test,
} from '../../../../packages/web/e2e/api';

// While a player's live bracket stream is connected, it alone keeps the
// bracket current: the server re-reads the bracket for it every second, so
// the page does not read the same route again over HTTP.

const BRACKET =
  /^\/p\/codelink-bracket\/api\/plugins\/codelink-bracket\/contests\/1\/bracket$/;

const MATCH =
  /^\/p\/codelink-bracket\/api\/plugins\/codelink-bracket\/contests\/1\/matches\/1$/;

/** Alice's (user 2) first-round match, waiting for both orders. */
const SNAPSHOT = {
  player_count: 2,
  matches: [
    {
      id: 1,
      round: 1,
      stage_count: 1,
      kind: 'elimination',
      third_place_enabled: false,
      stage_start_at_ms: null,
      ordering_deadline_ms: null,
      next_game_at_ms: null,
      pos: 0,
      player_a: 2,
      player_b: 3,
      player_a_name: 'alice',
      player_b_name: 'bob',
      group_a: [1, 2, 3],
      group_b: [4, 5, 6],
      order_a: null,
      order_b: null,
      tiebreak_problem: null,
      viewer_problem_ids: [4, 5, 6],
      wins_to_advance: 2,
      score_a: 0,
      score_b: 0,
      state: 'ordering',
      winner: null,
      decided_at_ms: 0,
      awaiting_submission_id: null,
      adjudication_reason: null,
      current_xiaoju_index: null,
      current_xiaoju_deadline_ms: null,
      current_xiaoju_opened_at_ms: null,
      games: [],
      starts_at_ms: null,
    },
  ],
};

test('a connected bracket stream stops the bracket polls', async ({ page }) => {
  await page.clock.install({ time: NOW });
  // The stream: one snapshot, then held open.
  await page.addInitScript((snapshot) => {
    const fetch = window.fetch.bind(window);
    window.fetch = (input, init) => {
      const accept = new Headers(init?.headers).get('Accept');
      if (
        accept === 'text/event-stream' &&
        // The core live stream asks too; only the bracket's is faked.
        String(input instanceof Request ? input.url : input).includes(
          '/bracket',
        )
      ) {
        const body = new ReadableStream<Uint8Array>({
          start(controller) {
            controller.enqueue(
              new TextEncoder().encode(
                `event: snapshot\ndata: ${JSON.stringify(snapshot)}\n\n`,
              ),
            );
          },
        });
        return Promise.resolve(
          new Response(body, {
            headers: { 'content-type': 'text/event-stream' },
          }),
        );
      }
      return fetch(input, init);
    };
  }, SNAPSHOT);
  let polls = 0;
  await mockApi(page, 'contestant', {
    plugins: ['codelink-bracket'],
    contestType: 'codelink-bracket',
    pluginRoutes: [
      [
        'GET',
        BRACKET,
        () => {
          polls += 1;
          return SNAPSHOT;
        },
      ],
    ],
  });
  await page.goto('/contests/1');
  await expect(
    page.getByRole('heading', { name: 'Spring Training Contest 2026' }),
  ).toBeVisible();
  await expect(page.getByRole('complementary')).toContainText('game reminders');
  await expect(page.getByText('Connecting to game reminders…')).toHaveCount(0);
  const before = polls;
  await page.clock.runFor(60_000);
  expect(polls - before).toBe(0);
});

test("a match's submission feed names outcomes and times in the UI language", async ({
  page,
}) => {
  await page.addInitScript(() =>
    localStorage.setItem('broccoli-locale', 'zh-CN'),
  );
  await mockApi(page, 'admin', {
    plugins: ['codelink-bracket'],
    contestType: 'codelink-bracket',
    pluginRoutes: [
      ['GET', BRACKET, () => SNAPSHOT],
      ['GET', MATCH, () => SNAPSHOT.matches[0]],
    ],
  });
  await page.route(/\/api\/v1\/contests\/1\/submissions(\?|$)/, (route) =>
    route.fulfill({
      json: cursorPage([
        { ...submission(7, 2, 'WrongAnswer'), contest_id: 1, problem_id: 1 },
        {
          ...submission(8, 2, 'Accepted'),
          contest_id: 1,
          problem_id: 2,
          status: 'Queued',
          verdict: null,
          parked_by: {
            plugin_id: 'codelink-bracket',
            provides: 'contest_type',
            reason: 'disabled',
          },
        },
      ]),
    }),
  );
  await page.goto('/contests/1/rankings');
  await page.getByText('alice').first().click();
  const sheet = page.getByRole('dialog');
  await expect(sheet.getByText('答案错误').first()).toBeVisible();
  await expect(
    sheet.getByText('等待评测：比赛插件「Codelink 淘汰赛」已停用').first(),
  ).toBeVisible();
  await expect(sheet.getByText('WrongAnswer')).toHaveCount(0);
  await expect(sheet.getByText('Queued', { exact: true })).toHaveCount(0);
  await expect(sheet.getByText(/[AP]M/)).toHaveCount(0);
});

test('a bracket stream the server refused for a while waits as long as it asked, online or not', async ({
  page,
}) => {
  await page.clock.install({ time: NOW });
  await mockApi(page, 'contestant', {
    plugins: ['codelink-bracket'],
    contestType: 'codelink-bracket',
    pluginRoutes: [['GET', BRACKET, () => SNAPSHOT]],
  });
  // A wait spreads by half again (its jitter at the middle): the retry
  // after a 60 s refusal comes at 90 s, the next one 90 s later, so at
  // 130 s exactly one has gone out.
  await page.addInitScript(() => {
    Math.random = () => 0.5;
  });
  // The stream: refused for a minute, every time.
  await page.addInitScript(() => {
    const fetch = window.fetch.bind(window);
    (window as unknown as { streams: number }).streams = 0;
    window.fetch = (input, init) => {
      const accept = new Headers(init?.headers).get('Accept');
      if (
        accept === 'text/event-stream' &&
        // The core live stream asks too; only the bracket's is faked.
        String(input instanceof Request ? input.url : input).includes(
          '/bracket',
        )
      ) {
        (window as unknown as { streams: number }).streams += 1;
        return Promise.resolve(
          new Response(
            JSON.stringify({ code: 'SERVICE_UNAVAILABLE', message: 'busy' }),
            {
              status: 503,
              headers: {
                'content-type': 'application/json',
                'retry-after': '60',
              },
            },
          ),
        );
      }
      return fetch(input, init);
    };
  });
  const streams = () =>
    page.evaluate(() => (window as unknown as { streams: number }).streams);
  await page.goto('/contests/1');
  await expect.poll(streams).toBe(1);
  // Coming back online says nothing about the server's own wait.
  await page.evaluate(() => window.dispatchEvent(new Event('online')));
  await page.clock.runFor(30_000);
  expect(await streams()).toBe(1);
  // The wait is the server's, spread by up to as much again.
  await page.clock.runFor(100_000);
  await expect.poll(streams).toBe(2);
});
