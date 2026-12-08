import {
  contest,
  expect,
  mockApi,
  type MockRoute,
  NOW,
  runClockUntil,
  test,
} from '../../../../packages/web/e2e/api';
import { checkPage } from '../../../../packages/web/e2e/page-check';

// The results presentation: the organizer's setup page with the final
// standings, then the board stepped through one press at a time, on this
// screen or on an audience screen driven from a presenter view.

const PAGE = '/contests/1/results-presentation';
const RESOLVER = '**/api/v1/p/icpc/api/plugins/icpc/contests/1/resolver';

for (const theme of ['light', 'dark']) {
  test(`admin ${PAGE} (${theme})`, async ({ page }, info) => {
    await checkPage(page, info, {
      viewer: 'admin',
      path: PAGE,
      theme,
      served: { plugins: ['icpc'], contestType: 'icpc' },
    });
  });
}

test('each press reveals one result, never one ahead', async ({ page }) => {
  await mockApi(page, 'admin', { plugins: ['icpc'], contestType: 'icpc' });
  await page.goto(PAGE);
  await expect(page.getByText('2 pending')).toBeVisible();
  await page.getByRole('button', { name: 'Present on this screen' }).click();

  const stage = page.getByRole('application', { name: 'Results presentation' });
  await expect(stage).toBeVisible();
  // The frozen board: Carol's frozen cell is still pending.
  await expect(stage.getByText('Carol solves B')).toHaveCount(0);

  await page.keyboard.press('ArrowRight'); // open Carol's pending cell
  await expect(stage.getByText(/Carol solves B/)).toHaveCount(0);
  await page.keyboard.press('PageDown'); // show it
  await expect(stage.getByText('Carol solves B, up 1 to #2')).toBeVisible();

  // Back undoes the result.
  await page.keyboard.press('ArrowLeft');
  await expect(stage.getByText(/Carol solves B/)).toHaveCount(0);
});

test('Enter on a focused control presses only that control', async ({
  page,
}) => {
  await mockApi(page, 'admin', { plugins: ['icpc'], contestType: 'icpc' });
  await page.goto(PAGE);
  await page.getByRole('button', { name: 'Present on this screen' }).click();
  const stage = page.getByRole('application', { name: 'Results presentation' });
  const toolbar = stage.getByRole('toolbar', { name: 'Presenter controls' });
  await toolbar.getByRole('button', { name: 'Start' }).focus();
  await page.keyboard.press('Enter'); // opens Carol's cell, no more
  await expect(stage.getByText(/Carol solves B/)).toHaveCount(0);
  await page.keyboard.press('Enter');
  await expect(stage.getByText('Carol solves B, up 1 to #2')).toBeVisible();
});

test('the board marks the medal lines the audience watches', async ({
  page,
}) => {
  await mockApi(page, 'admin', { plugins: ['icpc'], contestType: 'icpc' });
  await page.goto(PAGE);
  await page.getByRole('spinbutton', { name: 'Gold' }).fill('1');
  await page.getByRole('spinbutton', { name: 'Silver' }).fill('1');
  await page.getByRole('spinbutton', { name: 'Bronze' }).fill('0');
  await page.getByRole('button', { name: 'Present on this screen' }).click();
  const stage = page.getByRole('application', { name: 'Results presentation' });
  await expect(stage.getByText('Gold line')).toBeVisible();
  await expect(stage.getByText('Silver line')).toBeVisible();
  // No bronze medals: no bronze line.
  await expect(stage.getByText('Bronze line')).toHaveCount(0);
});

test('the champion is honoured before the final standings', async ({
  page,
}) => {
  await mockApi(page, 'admin', { plugins: ['icpc'], contestType: 'icpc' });
  await page.goto(PAGE);
  await page.getByRole('button', { name: 'Present on this screen' }).click();
  const stage = page.getByRole('application', { name: 'Results presentation' });
  await page.keyboard.press('j');
  const jump = page.getByRole('dialog', { name: 'Jump to team' });
  // Teams are listed by name, never by result.
  await expect(jump.getByRole('option')).toHaveText([/Alice/, /Bob/, /Carol/]);
  await jump.getByRole('button', { name: /Alice/ }).click();
  await page.keyboard.press('ArrowRight'); // Alice's place is final
  await page.keyboard.press('ArrowRight'); // and she is honoured
  await expect(stage.getByText('Champion')).toBeVisible();
  await page.keyboard.press('ArrowRight');
  await expect(
    stage.getByText('Final standings', { exact: true }),
  ).toBeVisible();
  await expect(
    stage.getByRole('button', { name: 'Reveal final board' }),
  ).toBeVisible();
});

test('a first solve is honoured in its row, and a card only when asked', async ({
  page,
}) => {
  await mockApi(page, 'admin', { plugins: ['icpc'], contestType: 'icpc' });
  await page.goto(PAGE);
  // Carol's place earns no medal, only her first solve.
  await page.getByRole('spinbutton', { name: 'Silver' }).fill('0');
  await page.getByRole('spinbutton', { name: 'Bronze' }).fill('0');
  await page.getByRole('button', { name: 'Present on this screen' }).click();
  const stage = page.getByRole('application', { name: 'Results presentation' });
  const badges = stage.getByText('First solve', { exact: true });
  // The legend's own entry.
  await expect(badges).toHaveCount(1);
  // Both pending results, then Bob's place.
  for (let press = 0; press < 5; press++) {
    await page.keyboard.press('ArrowRight');
  }
  await expect(badges).toHaveCount(1);
  await page.keyboard.press('ArrowRight'); // Carol's place is final
  await expect(badges).toHaveCount(2);
  await page.keyboard.press('ArrowRight'); // on to Alice, with no card
  await expect(stage.getByText(/First to solve/)).toHaveCount(0);
});

test('the setup page previews the final standings', async ({ page }) => {
  await mockApi(page, 'admin', { plugins: ['icpc'], contestType: 'icpc' });
  await page.goto(PAGE);
  const preview = page.getByRole('table');
  // Carol solves her pending problem and finishes second.
  await expect(preview.getByRole('row')).toHaveText([
    /#/,
    /Alice/,
    /Carol/,
    /Bob/,
  ]);
  await page.getByPlaceholder('Search teams').fill('bob');
  await expect(preview.getByRole('row')).toHaveText([/#/, /Bob/]);
});

test('the audience screen follows the presenter view', async ({
  page,
  context,
}) => {
  await mockApi(page, 'admin', { plugins: ['icpc'], contestType: 'icpc' });
  await page.goto(PAGE);
  const opened = context.waitForEvent('page');
  await page.getByRole('button', { name: 'Open audience screen' }).click();
  const audience = await opened;
  await mockApi(audience, 'admin', { plugins: ['icpc'], contestType: 'icpc' });
  const screen = audience.getByRole('application', {
    name: 'Results presentation',
  });
  await expect(page.getByText('Audience screen connected')).toBeVisible();
  // The presenter sees the next result before the audience does.
  await expect(page.getByText('Carol · open B')).toBeVisible();
  await expect(page.getByText('Carol solves B → #2')).toBeVisible();
  await expect(screen.getByText(/Carol solves B/)).toHaveCount(0);
  // The audience screen shows no controls.
  await expect(screen.getByRole('toolbar')).toHaveCount(0);

  await page.keyboard.press('ArrowRight');
  await page.keyboard.press('ArrowRight');
  await expect(screen.getByText('Carol solves B, up 1 to #2')).toBeVisible();
  // A clicker aimed at the audience screen drives the show too.
  await audience.keyboard.press('ArrowLeft');
  await expect(screen.getByText(/Carol solves B/)).toHaveCount(0);
});

test('a contestant cannot open the presentation', async ({ page }) => {
  await mockApi(page, 'contestant', { plugins: ['icpc'], contestType: 'icpc' });
  await page.goto(PAGE);
  await expect(
    page.getByText('Only organizers can present results.'),
  ).toBeVisible();
});

test('a running contest says when its results can be presented', async ({
  page,
}) => {
  await mockApi(page, 'admin', { plugins: ['icpc'], contestType: 'icpc' });
  await page.route(RESOLVER, (route) =>
    route.fulfill({
      status: 409,
      json: { code: 'icpc.REVEAL_BEFORE_END', message: '' },
    }),
  );
  await page.goto(PAGE);
  await expect(page.getByText('Contest still running')).toBeVisible();
  await expect(
    page.getByRole('button', { name: 'Present on this screen' }),
  ).toHaveCount(0);
});

/** Contest 1 as `GET /contests/1` answers it, with these fields replaced. */
const contestOne = (fields: Record<string, unknown>): MockRoute => [
  'GET',
  /^\/contests\/1$/,
  () => ({
    ...contest(1, 'Spring Training Contest 2026', -60, 240, 'running'),
    ...fields,
  }),
];

test('a contest that has not started says so, not that it is running', async ({
  page,
}) => {
  await mockApi(page, 'admin', {
    plugins: ['icpc'],
    contestType: 'icpc',
    pluginRoutes: [
      contestOne(
        contest(1, 'Warm-up', 5 * 24 * 60, 5 * 24 * 60 + 180, 'upcoming'),
      ),
    ],
  });
  await page.route(RESOLVER, (route) =>
    route.fulfill({
      status: 409,
      json: { code: 'icpc.REVEAL_BEFORE_END', message: '' },
    }),
  );
  await page.goto(PAGE);
  await expect(page.getByText('Contest not started')).toBeVisible();
  await expect(page.getByText('Contest still running')).toHaveCount(0);
  await expect(page.getByText(/It starts on Jun 6, 2026/)).toBeVisible();
});

test('a running contest names when it closes for its last contestant', async ({
  page,
}) => {
  // Ends Jun 1, but a contestant's extra time keeps it open until Jun 5.
  await mockApi(page, 'admin', {
    plugins: ['icpc'],
    contestType: 'icpc',
    pluginRoutes: [
      contestOne({
        timeline: {
          ends_at: new Date(NOW + 240 * 60_000).toISOString(),
          paused_since: null,
          closes_at: new Date(NOW + 4 * 24 * 3_600_000).toISOString(),
        },
      }),
    ],
  });
  await page.route(RESOLVER, (route) =>
    route.fulfill({
      status: 409,
      json: { code: 'icpc.REVEAL_BEFORE_END', message: '' },
    }),
  );
  await page.goto(PAGE);
  await expect(
    page.getByText(/Available after it ends \(Jun 5, 2026/),
  ).toBeVisible();
});

test('the setup opens by itself once the contest closes', async ({ page }) => {
  await page.clock.install({ time: NOW });
  let ended = false;
  await mockApi(page, 'admin', {
    plugins: ['icpc'],
    contestType: 'icpc',
    // The clock runs to the close: the server's must run with it.
    dateFollowsClock: true,
    pluginRoutes: [
      [
        'GET',
        /^\/contests\/1$/,
        () =>
          contest(
            1,
            'Spring Training Contest 2026',
            -60,
            1,
            ended ? 'ended' : 'running',
          ),
      ],
    ],
  });
  await page.route(RESOLVER, (route) =>
    ended
      ? route.fallback()
      : route.fulfill({
          status: 409,
          json: { code: 'icpc.REVEAL_BEFORE_END', message: '' },
        }),
  );
  // Let the clock run, from where `mockApi` pinned it.
  await page.clock.setSystemTime(NOW);
  await page.goto(PAGE);
  await expect(page.getByText('Contest still running')).toBeVisible();
  ended = true;
  await runClockUntil(page, () =>
    expect(
      page.getByRole('button', { name: 'Present on this screen' }),
    ).toBeVisible({ timeout: 1_000 }),
  );
});
