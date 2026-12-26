import {
  contest,
  expect,
  mockApi,
  type MockRoute,
  NOW,
  type Page,
  runClockUntil,
  test,
} from '../../../../packages/web/e2e/api';
import { checkPage } from '../../../../packages/web/e2e/page-check';
import type { ResolverView } from '../src/contract.gen';
import { RESOLVER as RESOLVER_ROUTE } from './routes';

// The results presentation: the organizer's setup page with the final
// standings, then the board stepped through one press at a time, on this
// screen or on an audience screen driven from a presenter view.

const PAGE = '/contests/1/results-presentation';
const RESOLVER = '**/api/v1/p/icpc/api/plugins/icpc/contests/1/resolver';
const CEREMONY = '**/api/v1/p/icpc/api/plugins/icpc/contests/1/ceremony';

interface Write {
  action: string;
  presenter: string;
  seq: number;
  spot?: { at: string; step?: number; beat?: string };
  medals?: { gold: number; silver: number; bronze: number };
  restart?: boolean;
  take_over: boolean;
}

/**
 * Takes every write the presenter sends the ceremony on air, as a server
 * that is `up()` would, and refuses each while it is not.
 */
async function ceremonyServer(
  page: Page,
  up: () => boolean = () => true,
  /** Holds the answer to each start until it settles. */
  startAnswered: Promise<void> = Promise.resolve(),
) {
  const writes: Write[] = [];
  await page.route(CEREMONY, async (route) => {
    if (!up()) {
      return route.fulfill({
        status: 500,
        json: { code: 'INTERNAL_ERROR', message: '' },
      });
    }
    const write = route.request().postDataJSON() as Write;
    writes.push(write);
    if (write.action === 'start') await startAnswered;
    return route.fulfill({
      json: {
        ceremony: {
          presenter: write.presenter,
          seq: write.seq,
          spot: write.spot,
        },
      },
    });
  });
  return writes;
}

/** Opens the presenter view, with the audience screen in another window. */
async function presenterView(page: Page, context: ReturnType<Page['context']>) {
  const opened = context.waitForEvent('page');
  await page.getByRole('button', { name: 'Open audience screen' }).click();
  const audience = await opened;
  await mockApi(audience, 'admin', { plugins: ['icpc'], contestType: 'icpc' });
  await expect(page.getByText('Audience screen connected')).toBeVisible();
}

/** Puts the presentation on the stream, as the presenter chooses to. */
async function onStream(page: Page) {
  await page.getByRole('switch', { name: 'Show on the stream' }).click();
}

/** The ceremony presentation as the server answers it, with `ceremony` on air. */
const pinned = (ceremony: Record<string, unknown>): MockRoute => [
  'GET',
  RESOLVER_ROUTE[1],
  (...args) => ({
    ...(RESOLVER_ROUTE[2](...args) as object),
    ceremony: {
      presenter: 'another-window',
      seq: 4,
      spot: { at: 'start' },
      medals: { gold: 1, silver: 1, bronze: 1 },
      board_changed: false,
      ...ceremony,
    },
  }),
];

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
  // Off the stream until the presenter puts it there, and back off again.
  await expect(page.getByText('Not on the stream')).toBeVisible();
  await page.getByRole('button', { name: 'Go on air' }).click();
  await expect(page.getByText('On the stream, in step')).toBeVisible();
  await page.getByRole('button', { name: 'Off air' }).click();
  await expect(page.getByText('Not on the stream')).toBeVisible();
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

test('presses made off the stream send nothing', async ({ page }) => {
  await mockApi(page, 'admin', { plugins: ['icpc'], contestType: 'icpc' });
  const writes = await ceremonyServer(page);
  await page.goto(PAGE);
  await page.getByRole('button', { name: 'Present on this screen' }).click();
  const stage = page.getByRole('application', { name: 'Results presentation' });
  await page.keyboard.press('ArrowRight');
  await page.keyboard.press('ArrowRight');
  await expect(stage.getByText('Carol solves B, up 1 to #2')).toBeVisible();
  expect(writes).toEqual([]);
  // A rehearsal shows nothing of the stream to the audience.
  await expect(page.locator('[data-on-air]')).toHaveCount(0);
});

test('each press moves the stream to it', async ({ page }) => {
  await mockApi(page, 'admin', { plugins: ['icpc'], contestType: 'icpc' });
  const writes = await ceremonyServer(page);
  await page.goto(PAGE);
  await onStream(page);
  await page.getByRole('button', { name: 'Present on this screen' }).click();
  await expect.poll(() => writes.at(-1)?.action).toBe('start');
  expect(writes[0].spot).toEqual({ at: 'start' });

  await page.keyboard.press('ArrowRight'); // open Carol's pending cell
  await expect
    .poll(() => writes.at(-1)?.spot)
    .toEqual({ at: 'beat', step: 0, beat: 'arm' });
  await page.keyboard.press('ArrowLeft');
  await expect.poll(() => writes.at(-1)?.spot).toEqual({ at: 'start' });
  // Later presses carry later numbers, from the one presenter.
  const moves = writes.slice(1);
  expect(moves.map((w) => w.action)).toEqual(moves.map(() => 'move'));
  expect(moves.map((w) => w.seq)).toEqual(moves.map((_, i) => i + 2));
  expect(new Set(writes.map((w) => w.presenter)).size).toBe(1);
  // While the stream keeps up, the audience sees nothing of it.
  await expect(page.locator('[data-on-air]')).toHaveCount(0);
});

test('a stream out of reach says so and catches up by itself', async ({
  page,
}) => {
  await mockApi(page, 'admin', { plugins: ['icpc'], contestType: 'icpc' });
  let up = false;
  const writes = await ceremonyServer(page, () => up);
  await page.goto(PAGE);
  await onStream(page);
  await page.getByRole('button', { name: 'Present on this screen' }).click();
  await expect(
    page.getByText('Stream not reached yet, retrying'),
  ).toBeVisible();

  up = true;
  await expect(page.locator('[data-on-air]')).toHaveCount(0);
  expect(writes.at(-1)).toMatchObject({
    action: 'start',
    spot: { at: 'start' },
  });

  up = false;
  await page.keyboard.press('ArrowRight');
  await expect(
    page.getByText('Stream is at step 0 of 5, retrying'),
  ).toBeVisible();
  up = true;
  await expect(page.locator('[data-on-air]')).toHaveCount(0);
  expect(writes.at(-1)).toMatchObject({
    action: 'move',
    spot: { at: 'beat', step: 0, beat: 'arm' },
  });
});

test("another presenter's stream is left alone until taken over", async ({
  page,
}) => {
  await mockApi(page, 'admin', {
    plugins: ['icpc'],
    contestType: 'icpc',
    pluginRoutes: [pinned({ spot: { at: 'beat', step: 0, beat: 'resolve' } })],
  });
  const writes = await ceremonyServer(page);
  let reads = 0;
  page.on('requestfinished', (request) => {
    if (request.url().endsWith('/contests/1/resolver')) reads += 1;
  });
  await page.goto(PAGE);
  await page.getByRole('button', { name: 'Present on this screen' }).click();
  await expect(
    page.getByText('Another presenter drives the stream'),
  ).toBeVisible();
  await page.keyboard.press('ArrowRight');
  await expect(page.getByText(/Carol/).first()).toBeVisible();
  expect(writes).toEqual([]);

  const before = reads;
  await page.getByRole('button', { name: 'Take over' }).click();
  // Taking over reads where the stream stands and moves this window there,
  // sending nothing: the stream stays on the result it shows.
  await expect.poll(() => reads).toBe(before + 1);
  await expect(page.locator('[data-on-air]')).toHaveCount(0);
  expect(writes).toEqual([]);
  // The next press is the one after it, taking the stream over.
  await page.keyboard.press('ArrowRight');
  await expect
    .poll(() => writes.at(-1))
    .toMatchObject({
      action: 'move',
      take_over: true,
      spot: { at: 'beat', step: 1, beat: 'arm' },
    });
  expect(writes).toHaveLength(1);
});

test('a board changed under the stream can restart it', async ({ page }) => {
  let changed = true;
  await mockApi(page, 'admin', {
    plugins: ['icpc'],
    contestType: 'icpc',
    pluginRoutes: [
      [
        'GET',
        RESOLVER_ROUTE[1],
        (...args) =>
          changed
            ? pinned({ board_changed: true })[2](...args)
            : RESOLVER_ROUTE[2](...args),
      ],
    ],
  });
  const writes = await ceremonyServer(page);
  await page.goto(PAGE);
  await expect(
    page.getByText(
      'The board changed since the ceremony started on the stream.',
    ),
  ).toBeVisible();
  changed = false;
  await page.getByRole('button', { name: 'Take off the stream' }).click();
  await expect(page.getByText(/The board changed/)).toHaveCount(0);
  expect(writes).toEqual([
    expect.objectContaining({ action: 'stop', take_over: true }),
  ]);
});

test('a reload goes on from where the stream is, sending nothing until a press', async ({
  page,
}) => {
  await page.addInitScript(() =>
    sessionStorage.setItem('icpc-ceremony-presenter:1', 'this-window'),
  );
  await mockApi(page, 'admin', {
    plugins: ['icpc'],
    contestType: 'icpc',
    pluginRoutes: [
      pinned({
        presenter: 'this-window',
        seq: 4,
        spot: { at: 'beat', step: 0, beat: 'resolve' },
      }),
    ],
  });
  const writes = await ceremonyServer(page);
  await page.goto(PAGE);
  await expect(page.getByText('The ceremony is on the stream.')).toBeVisible();
  await page.getByRole('button', { name: 'Present on this screen' }).click();
  const stage = page.getByRole('application', { name: 'Results presentation' });
  await expect(stage).toBeVisible();
  expect(writes).toEqual([]);

  // The stage reopened on the result the stream shows: the next press is
  // the one after it.
  await page.keyboard.press('ArrowRight');
  await expect
    .poll(() => writes.at(-1))
    .toEqual({
      action: 'move',
      presenter: 'this-window',
      seq: 5,
      spot: { at: 'beat', step: 1, beat: 'arm' },
      take_over: false,
    });
});

test('the setup takes a ceremony off the stream', async ({ page }) => {
  await mockApi(page, 'admin', {
    plugins: ['icpc'],
    contestType: 'icpc',
    pluginRoutes: [pinned({})],
  });
  const writes = await ceremonyServer(page);
  await page.goto(PAGE);
  await page.getByRole('button', { name: 'Take off the stream' }).click();
  await expect
    .poll(() => writes)
    .toEqual([expect.objectContaining({ action: 'stop', take_over: true })]);
});

for (const choice of ['back', 'here'] as const) {
  test(`going on air past the opening asks first (${choice})`, async ({
    page,
    context,
  }) => {
    await mockApi(page, 'admin', { plugins: ['icpc'], contestType: 'icpc' });
    const writes = await ceremonyServer(page);
    await page.goto(PAGE);
    await presenterView(page, context);
    await page.keyboard.press('ArrowRight');
    await page.keyboard.press('ArrowRight');
    await expect(page.getByText('Carol solves B → #2')).toHaveCount(0);
    await page.getByRole('button', { name: 'Go on air' }).click();
    const dialog = page.getByRole('dialog');
    await expect(dialog).toContainText(
      'The stream will show step 1 of 5 at once.',
    );
    expect(writes).toEqual([]);
    if (choice === 'back') {
      await dialog
        .getByRole('button', { name: 'Back to the start and go on air' })
        .click();
      await expect.poll(() => writes).toHaveLength(1);
      expect(writes[0]).toMatchObject({
        action: 'start',
        spot: { at: 'start' },
      });
      // The window went back with it: the next result is the first again.
      await expect(page.getByText('Carol solves B → #2')).toBeVisible();
    } else {
      await dialog.getByRole('button', { name: 'Show step 1' }).click();
      await expect.poll(() => writes).toHaveLength(1);
      expect(writes[0]).toMatchObject({
        action: 'start',
        spot: { at: 'beat', step: 0, beat: 'resolve' },
      });
    }
    await expect(page.getByText('On the stream, in step')).toBeVisible();
  });
}

test('off air while the start is on its way takes the start back off', async ({
  page,
  context,
}) => {
  await mockApi(page, 'admin', { plugins: ['icpc'], contestType: 'icpc' });
  let answer = () => {};
  const writes = await ceremonyServer(
    page,
    () => true,
    new Promise<void>((resolve) => (answer = resolve)),
  );
  await page.goto(PAGE);
  await presenterView(page, context);
  await page.getByRole('button', { name: 'Go on air' }).click();
  await expect(page.getByText('Sending to the stream')).toBeVisible();
  await expect.poll(() => writes.map((w) => w.action)).toEqual(['start']);
  await page.getByRole('button', { name: 'Off air' }).click();
  // Nothing is decided until the start lands; then it comes off.
  expect(writes.map((w) => w.action)).toEqual(['start']);
  answer();
  await expect
    .poll(() => writes.map((w) => w.action))
    .toEqual(['start', 'stop']);
  await expect(page.getByText('Not on the stream')).toBeVisible();
});

test('taking over shows the board the stream pinned, not the one loaded', async ({
  page,
}) => {
  let reads = 0;
  await mockApi(page, 'admin', {
    plugins: ['icpc'],
    contestType: 'icpc',
    pluginRoutes: [
      [
        'GET',
        RESOLVER_ROUTE[1],
        (...args) => {
          reads += 1;
          const answer = pinned({
            spot: { at: 'beat', step: 0, beat: 'resolve' },
          })[2](...args) as {
            teams: { display_name: string }[];
          };
          // The board read at take over differs from the one loaded, as
          // after a rejudge; its names are marked to tell which is up.
          if (reads === 1) return answer;
          return {
            ...answer,
            teams: answer.teams.map((team) => ({
              ...team,
              display_name: `${team.display_name} (pinned)`,
            })),
          };
        },
      ],
    ],
  });
  const writes = await ceremonyServer(page);
  await page.goto(PAGE);
  await page.getByRole('button', { name: 'Present on this screen' }).click();
  const stage = page.getByRole('application', { name: 'Results presentation' });
  await expect(stage.getByText('Alice', { exact: true })).toBeVisible();
  await page.getByRole('button', { name: 'Take over' }).click();
  // The board taken over dissolves in over the one loaded, then stands alone.
  await expect(stage.getByText('Alice (pinned)')).toHaveCount(1);
  await expect(stage.getByText('Alice (pinned)')).toBeVisible();
  expect(writes).toEqual([]);
  await page.keyboard.press('ArrowRight');
  await expect
    .poll(() => writes.at(-1))
    .toMatchObject({
      action: 'move',
      take_over: true,
      spot: { at: 'beat', step: 1, beat: 'arm' },
    });
});

/** This window is the presenter the stream's ceremony names. */
const asThisWindow = (page: Page) =>
  page.addInitScript(() =>
    sessionStorage.setItem('icpc-ceremony-presenter:1', 'this-window'),
  );

/** The ceremony with a rejudge: Bob's frozen try is accepted after all. */
const rejudged = (...args: Parameters<MockRoute[2]>) => {
  const answer = RESOLVER_ROUTE[2](...args) as ResolverView;
  return {
    ...answer,
    steps: answer.steps.map((step) =>
      step.kind === 'reveal' && step.team === 1
        ? {
            ...step,
            cell: { attempts: 0, solved: true, time: 280, penalty: 280 },
            score: {
              solved: 1,
              penalty: 280,
              solve_minutes_latest_first: [280],
            },
          }
        : step,
    ),
  };
};

test("a second presenter's window gives the medals the stream pinned", async ({
  page,
}) => {
  await mockApi(page, 'admin', {
    plugins: ['icpc'],
    contestType: 'icpc',
    pluginRoutes: [pinned({ medals: { gold: 2, silver: 0, bronze: 0 } })],
  });
  await page.goto(PAGE);
  const gold = page.getByRole('spinbutton', { name: 'Gold' });
  await expect(gold).toHaveValue('2');
  await expect(gold).toBeDisabled();
  await page.getByRole('button', { name: 'Present on this screen' }).click();
  const stage = page.getByRole('application', { name: 'Results presentation' });
  await expect(stage.getByText('Gold line')).toBeVisible();
  await expect(stage.getByText('Silver line')).toHaveCount(0);
});

test('a new verdict keeps the medals and settings', async ({ page }) => {
  let changed = false;
  await mockApi(page, 'admin', {
    plugins: ['icpc'],
    contestType: 'icpc',
    pluginRoutes: [
      [
        'GET',
        RESOLVER_ROUTE[1],
        (...args) => (changed ? rejudged : RESOLVER_ROUTE[2])(...args),
      ],
    ],
  });
  await page.goto(PAGE);
  await page.getByRole('spinbutton', { name: 'Gold' }).fill('3');
  await page
    .getByRole('switch', { name: 'Award card for first solves' })
    .click();
  changed = true;
  await page.reload();
  // The rejudge is on the board.
  await expect(page.getByRole('table').getByRole('row').nth(3)).toContainText(
    '280',
  );
  await expect(page.getByRole('spinbutton', { name: 'Gold' })).toHaveValue('3');
  await expect(
    page.getByRole('switch', { name: 'Award card for first solves' }),
  ).toBeChecked();
});

test('starting over on the stream takes the board as it stands', async ({
  page,
}) => {
  await asThisWindow(page);
  let restarted = false;
  await mockApi(page, 'admin', {
    plugins: ['icpc'],
    contestType: 'icpc',
    pluginRoutes: [
      [
        'GET',
        RESOLVER_ROUTE[1],
        (...args) =>
          restarted
            ? {
                ...rejudged(...args),
                ceremony: {
                  presenter: 'this-window',
                  seq: 5,
                  spot: { at: 'start' },
                  medals: { gold: 1, silver: 1, bronze: 1 },
                  board_changed: false,
                },
              }
            : pinned({
                presenter: 'this-window',
                board_changed: true,
                spot: { at: 'beat', step: 0, beat: 'resolve' },
              })[2](...args),
      ],
    ],
  });
  const writes = await ceremonyServer(page);
  await page.goto(PAGE);
  await page.getByRole('button', { name: 'Start over' }).click();
  expect(writes).toEqual([]);
  restarted = true;
  await page
    .getByRole('dialog')
    .getByRole('button', { name: 'Start over' })
    .click();
  await expect(page.getByRole('dialog')).toHaveCount(0);
  expect(writes).toEqual([
    {
      action: 'start',
      presenter: 'this-window',
      seq: 5,
      spot: { at: 'start' },
      medals: { gold: 1, silver: 1, bronze: 1 },
      restart: true,
    },
  ]);
  await expect(page.getByText(/The board changed/)).toHaveCount(0);
  await page.getByRole('button', { name: 'Present on this screen' }).click();
  await page.keyboard.press('ArrowRight');
  await expect
    .poll(() => writes.at(-1))
    .toMatchObject({
      action: 'move',
      seq: 6,
      spot: { at: 'beat', step: 0, beat: 'arm' },
    });
});

test('opened off the stream, a ceremony this window drove comes off it', async ({
  page,
}) => {
  await asThisWindow(page);
  await mockApi(page, 'admin', {
    plugins: ['icpc'],
    contestType: 'icpc',
    pluginRoutes: [pinned({ presenter: 'this-window' })],
  });
  const writes = await ceremonyServer(page);
  await page.goto(PAGE);
  const onStreamSwitch = page.getByRole('switch', {
    name: 'Show on the stream',
  });
  await expect(onStreamSwitch).toBeChecked();
  await onStreamSwitch.click();
  await page.getByRole('button', { name: 'Present on this screen' }).click();
  await expect.poll(() => writes.map((w) => w.action)).toEqual(['stop']);
  await page.keyboard.press('ArrowRight');
  await page.keyboard.press('ArrowRight');
  await expect(page.getByText('Carol solves B, up 1 to #2')).toBeVisible();
  expect(writes.map((w) => w.action)).toEqual(['stop']);
});

test('a start puts the board as it stands on the stage and the stream', async ({
  page,
  context,
}) => {
  let changed = false;
  await mockApi(page, 'admin', {
    plugins: ['icpc'],
    contestType: 'icpc',
    pluginRoutes: [
      [
        'GET',
        RESOLVER_ROUTE[1],
        (...args) => (changed ? rejudged : RESOLVER_ROUTE[2])(...args),
      ],
    ],
  });
  const writes = await ceremonyServer(page);
  await page.goto(PAGE);
  await presenterView(page, context);
  await expect(page.getByText('Bob misses B')).toBeVisible();
  changed = true;
  await page.getByRole('button', { name: 'Go on air' }).click();
  await expect(page.getByText('Bob solves B')).toBeVisible();
  await expect(page.getByText('Bob misses B')).toHaveCount(0);
  await expect(page.getByText('On the stream, in step')).toBeVisible();
  expect(writes.map((w) => [w.action, w.spot])).toEqual([
    ['start', { at: 'start' }],
  ]);
});

test('the presenter hears that the results changed, the audience does not', async ({
  page,
  context,
}) => {
  await page.clock.install({ time: NOW });
  let changed = false;
  await mockApi(page, 'admin', {
    plugins: ['icpc'],
    contestType: 'icpc',
    dateFollowsClock: true,
    pluginRoutes: [
      [
        'GET',
        RESOLVER_ROUTE[1],
        (...args) => (changed ? rejudged : RESOLVER_ROUTE[2])(...args),
      ],
    ],
  });
  await page.clock.setSystemTime(NOW);
  await page.goto(PAGE);
  await presenterView(page, context);
  const notice = page.getByText(
    'Results changed since this presentation started.',
  );
  await expect(notice).toHaveCount(0);
  changed = true;
  await runClockUntil(page, () => expect(notice).toBeVisible({ timeout: 500 }));
  // The show keeps the board it started with.
  await expect(page.getByText('Bob misses B')).toBeVisible();
  await expect(
    context.pages()[1].getByText(/Results changed since/),
  ).toHaveCount(0);
});

test('publishing at the end keeps the board on stage', async ({ page }) => {
  let changed = false;
  await mockApi(page, 'admin', {
    plugins: ['icpc'],
    contestType: 'icpc',
    pluginRoutes: [
      [
        'GET',
        RESOLVER_ROUTE[1],
        (...args) =>
          changed
            ? { ...rejudged(...args), revealed: true }
            : RESOLVER_ROUTE[2](...args),
      ],
      [
        'POST',
        /^\/p\/icpc\/api\/plugins\/icpc\/contests\/1\/reveal$/,
        () => {
          changed = true;
          return { revealed: true };
        },
      ],
    ],
  });
  await page.goto(PAGE);
  await page.getByRole('button', { name: 'Present on this screen' }).click();
  const stage = page.getByRole('application', { name: 'Results presentation' });
  for (let press = 0; press < 12; press++) {
    await page.keyboard.press('ArrowRight');
  }
  const publish = stage.getByRole('button', { name: 'Reveal final board' });
  await publish.click();
  await page
    .getByRole('dialog')
    .getByRole('button', { name: 'Reveal final board' })
    .click();
  await expect(publish).toHaveCount(0);
  await expect(
    stage.getByText('Final standings', { exact: true }),
  ).toBeVisible();
  // Bob's rejudged solve waits for the next presentation.
  await expect(stage.getByText('280')).toHaveCount(0);
});

test('Space after going on air is a press, not off air', async ({
  page,
  context,
}) => {
  await mockApi(page, 'admin', { plugins: ['icpc'], contestType: 'icpc' });
  const writes = await ceremonyServer(page);
  await page.goto(PAGE);
  await presenterView(page, context);
  await page.getByRole('button', { name: 'Go on air' }).click();
  await expect(page.getByText('On the stream, in step')).toBeVisible();
  await page.keyboard.press('Space');
  await expect
    .poll(() => writes.map((w) => [w.action, w.spot]))
    .toEqual([
      ['start', { at: 'start' }],
      ['move', { at: 'beat', step: 0, beat: 'arm' }],
    ]);
});
