import {
  ErrorReply,
  expect,
  mockApi,
  type MockRoute,
  NOW,
  type Page,
  test,
} from '../../../../packages/web/e2e/api';
import type { Served } from '../src/contract.gen';
import { board, FEED, servePictures, show } from './data';
import { keyOf, studio } from './studio';

// The MC's tablet: the crib for what is on air, read with the broadcast key
// in the address's fragment, with no sign-in.

const KEY = keyOf('desk', 'mc');
const PAGE = `/screen/contests/1/mc#key=${KEY}`;

/** The engine's list as studio serves the desk key: two stories. */
const SERVED: Served = {
  version: 3,
  stale: false,
  heard_ms_ago: 400,
  engine: 'director@0.1.0',
  list: [
    {
      id: 'first-solve:C',
      shot: { scene: 'first-solve', params: { problem: 'C' } },
      reason: { key: 'first-solve', team: 1003, problem: 'C' },
      stakes: 'high',
      expires_at_seconds: 99_999,
    },
    {
      id: 'many-tries:1005:B',
      shot: { scene: 'team', params: { team: 1005 } },
      reason: { key: 'many-tries', team: 1005, problem: 'B', tries: 6 },
      stakes: 'filler',
      expires_at_seconds: 99_999,
    },
  ],
};

const at = (path: string) => new RegExp(`^${path.replace(/[/.]/g, '\\$&')}$`);

const crib = {
  teams: [{ user_id: 1003, pronunciation: 'jīn tiān yě yào A C' }],
  problems: [
    {
      problem_id: 100,
      label: 'A',
      title: 'Assignments',
      idea: 'Greedy by deadline',
      note: 'Setter expects this first.',
    },
    { problem_id: 101, label: 'B', title: 'Bridges', idea: '', note: '' },
  ],
  limits: { idea: 200, note: 2000 },
};

async function open(
  page: Page,
  routes: MockRoute[] = [],
  {
    before = false,
    suggestions = () => SERVED,
  }: { before?: boolean; suggestions?: () => Served | ErrorReply } = {},
) {
  await page.setViewportSize({ width: 1180, height: 820 });
  const unanswered = await mockApi(page, 'guest', {
    plugins: ['studio'],
    pluginRoutes: [
      ...routes,
      studio('GET /crib', () => crib),
      studio('GET /suggestions', suggestions),
    ],
    dateFollowsClock: before,
  });
  // The mocked contest started an hour before NOW.
  if (before) await page.clock.setFixedTime(NOW - 85 * 60_000);
  await servePictures(page, KEY, new Set());
  const unkeyed: string[] = [];
  page.on('request', (request) => {
    const url = request.url();
    if (!url.includes('/p/studio/') || !url.includes('/contests/1/')) return;
    if (request.headers()['x-broadcast-key'] !== KEY) unkeyed.push(url);
  });
  await page.goto(PAGE);
  await expect(page.getByTestId('mc')).toBeVisible();
  return { unanswered, unkeyed };
}

test.describe('MC tablet', () => {
  test('opens the team on air with how to say its name, reading with the key', async ({
    page,
  }) => {
    const { unanswered, unkeyed } = await open(page, [
      studio('GET /show', () => show('team', { team: 1003 })),
    ]);
    const team = page.getByTestId('mc-team');
    await expect(team).toContainText('今天也要AC');
    await expect(team).toContainText('Zhejiang University');
    await expect(page.getByTestId('mc-says')).toHaveText('jīn tiān yě yào A C');
    expect(unkeyed).toEqual([]);
    expect(unanswered).toEqual([]);
  });

  test('names the team up next, marks it in the list, and opens it when pressed', async ({
    page,
  }) => {
    await open(page, [
      studio('GET /show', () => ({
        ...show('team', { team: 1003 }),
        preview: { scene: 'team', params: { team: 1005 } },
      })),
    ]);
    const next = page.locator('[data-cell="next"]');
    const name = board(false).rows.find(
      (r) => r.user_id === 1005,
    )!.display_name;
    await expect(page.locator('[data-cell="air"]')).toContainText('今天也要AC');
    await expect(next).toContainText(`Team card · ${name}`);
    await expect(
      page
        .getByRole('list', { name: 'Teams' })
        .getByRole('button')
        .filter({ hasText: name })
        .getByText('Next'),
    ).toBeVisible();
    await next.click();
    await expect(page.getByTestId('mc-team')).toContainText(name);
  });

  test('a suggestion about no team or problem only reads', async ({ page }) => {
    await open(page, [studio('GET /show', () => show('board'))], {
      suggestions: () => ({
        ...SERVED,
        list: [
          {
            id: 'freeze-soon',
            shot: { scene: 'board', params: {} },
            reason: { key: 'freeze-soon', minutes: 5 },
            stakes: 'normal',
            expires_at_seconds: 99_999,
          },
        ],
      }),
    });
    await page.getByRole('tab', { name: 'Suggestions' }).click();
    const list = page.getByRole('list', { name: 'Suggestions' });
    await expect(list.getByRole('listitem')).toHaveCount(1);
    await expect(list.getByRole('button')).toHaveCount(0);
  });

  test('during a replay, says which story it replays and opens its team', async ({
    page,
  }) => {
    await open(page, [
      studio('GET /show', () => ({
        ...show('replay', { team: 1003, verdict_at_ms: NOW - 10_000 }),
        aired: {
          team: 1003,
          verdict_at_ms: NOW - 10_000,
          why: { key: 'first-solve', team: 1003, problem: 'C' },
          at_ms: NOW - 20_000,
        },
        replay: { at_ms: NOW - 1_000, back: { scene: 'board', params: {} } },
      })),
    ]);
    await expect(page.getByTestId('mc-replay')).toHaveText(
      'Replay on air 今天也要AC solves C first',
    );
    await expect(page.getByTestId('mc-team')).toContainText('今天也要AC');
  });

  test('stays on a picked problem until told to follow the air again', async ({
    page,
  }) => {
    await open(page, [studio('GET /show', () => show('team', { team: 1003 }))]);
    await page.getByRole('tab', { name: 'Problems' }).click();
    await page
      .getByRole('list', { name: 'Problems' })
      .getByRole('button', { name: /^A/ })
      .click();
    const problem = page.getByTestId('mc-problem');
    await expect(problem).toContainText('Assignments');
    await expect(problem).toContainText('Greedy by deadline');
    await expect(problem).toContainText('Setter expects this first.');
    await expect(page.getByTestId('mc-team')).toHaveCount(0);

    await page.getByRole('button', { name: 'Follow on air' }).click();
    await expect(page.getByTestId('mc-team')).toContainText('今天也要AC');
  });

  test('before the start, says how to say a name and that a problem’s notes come at the start', async ({
    page,
  }) => {
    await open(
      page,
      [studio('GET /show', () => show('team', { team: 1003 }))],
      {
        before: true,
      },
    );
    await expect(page.getByTestId('mc-says')).toHaveText('jīn tiān yě yào A C');
    await page.getByRole('tab', { name: 'Problems' }).click();
    await page
      .getByRole('list', { name: 'Problems' })
      .getByRole('button', { name: /^A/ })
      .click();
    const problem = page.getByTestId('mc-problem');
    await expect(problem.getByRole('heading')).toHaveText('A');
    await expect(problem).toContainText(
      'The title and notes show here once the contest starts.',
    );
    await expect(problem).not.toContainText('No notes for this problem yet.');
  });

  test('says it is not updating while the board cannot be read, until it can', async ({
    page,
  }) => {
    let down = false;
    await open(page, [
      studio('GET /show', () => show('team', { team: 1003 })),
      [
        'GET',
        at(`${FEED}/board`),
        () =>
          down
            ? new ErrorReply(503, {
                code: 'DATABASE_UNAVAILABLE',
                message: 'down',
              })
            : board(false),
      ],
    ]);
    await expect(page.getByTestId('mc-team')).toContainText('今天也要AC');
    await expect(page.getByTestId('mc-stale')).toHaveCount(0);

    down = true;
    await page.clock.runFor(20_000);
    const stale = page.getByTestId('mc-stale');
    await expect(stale).toContainText(/Not updating for \d+ s/);
    // The last good answer stays on screen under the warning.
    await expect(page.getByTestId('mc-team')).toContainText('今天也要AC');

    down = false;
    await page.clock.runFor(20_000);
    await expect(stale).toHaveCount(0);
  });

  test('lists the director’s suggestions with their facts, and opens one in the crib', async ({
    page,
  }) => {
    const { unkeyed } = await open(page, [
      studio('GET /show', () => show('board')),
    ]);
    await page.getByRole('tab', { name: 'Suggestions' }).click();
    const list = page.getByRole('list', { name: 'Suggestions' });
    const rows = list.getByRole('button');
    await expect(rows).toHaveCount(2);
    await expect(rows.first()).toContainText('今天也要AC solves C first');
    // A second line of what the public board shows: the problem's count.
    await expect(rows.first()).toContainText(/C: \d+ of \d+ teams solved/);
    // The tablet takes nothing to air: no number keys, no shot names.
    await expect(list.locator('kbd')).toHaveCount(0);
    await rows.first().click();
    await expect(page.getByTestId('mc-problem')).toBeVisible();
    await expect(
      page.getByRole('button', { name: 'Follow on air' }),
    ).toBeVisible();
    // A team's story opens the team.
    await page.getByRole('tab', { name: 'Suggestions' }).click();
    await rows.nth(1).click();
    await expect(page.getByTestId('mc-team')).toBeVisible();
    expect(unkeyed).toEqual([]);
  });

  test('reads the list at a steady pace, says when it stopped on its own timer, and recovers', async ({
    page,
  }) => {
    let down = false;
    let reads = 0;
    await open(page, [studio('GET /show', () => show('board'))], {
      suggestions: () => {
        reads += 1;
        return down
          ? new ErrorReply(503, {
              code: 'DATABASE_UNAVAILABLE',
              message: 'down',
            })
          : SERVED;
      },
    });
    await page.getByRole('tab', { name: 'Suggestions' }).click();
    const rows = page
      .getByRole('list', { name: 'Suggestions' })
      .getByRole('button');
    await expect(rows).toHaveCount(2);
    // A key hears no change of the list, so it is read every 2 s.
    const before = reads;
    await page.clock.runFor(10_000);
    await expect.poll(() => reads - before).toBeGreaterThanOrEqual(4);

    down = true;
    await page.clock.runFor(10_000);
    await expect(page.getByTestId('suggestions-stopped')).toContainText(
      'Suggestions stopped updating',
    );
    // The desk cannot set them up: no link to setup.
    await expect(
      page.getByTestId('suggestions-stopped').getByRole('link'),
    ).toHaveCount(0);

    down = false;
    await page.clock.runFor(5_000);
    await expect(rows).toHaveCount(2);
  });

  test('says when no suggestions are running, without a setup link', async ({
    page,
  }) => {
    await open(page, [studio('GET /show', () => show('board'))], {
      suggestions: () => ({ ...SERVED, heard_ms_ago: null, list: [] }),
    });
    await page.getByRole('tab', { name: 'Suggestions' }).click();
    const off = page.getByTestId('suggestions-off');
    await expect(off).toHaveText(
      'Suggestions are not running. Ask the director to set them up.',
    );
    await expect(off.getByRole('link')).toHaveCount(0);
  });

  test('asks for the MC address when opened without a key', async ({
    page,
  }) => {
    await mockApi(page, 'guest', { plugins: ['studio'] });
    await page.goto('/screen/contests/1/mc');
    await expect(
      page.getByText('This page opens with a key for the MC tablet'),
    ).toBeVisible();
  });
});
