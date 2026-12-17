import {
  ErrorReply,
  expect,
  mockApi,
  type MockRoute,
  NOW,
  type Page,
  test,
} from '../../../../packages/web/e2e/api';
import { board, FEED, servePictures, SHOW, show } from './data';

// The MC's tablet: the crib for what is on air, read with the broadcast key
// in the address's fragment, with no sign-in.

const KEY = 'bk_mc_secret';
const PAGE = `/screen/contests/1/mc#key=${KEY}`;
const CRIB = '/p/studio/api/plugins/studio/contests/1/crib';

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

// What the server serves the desk key before the start: how to say each
// team's name, and no problem's title or notes.
const cribBefore = {
  ...crib,
  problems: crib.problems.map(({ title: _title, ...problem }) => ({
    ...problem,
    idea: '',
    note: '',
  })),
};

async function open(
  page: Page,
  routes: MockRoute[] = [],
  { before = false }: { before?: boolean } = {},
) {
  await page.setViewportSize({ width: 1180, height: 820 });
  const unanswered = await mockApi(page, 'guest', {
    plugins: ['studio'],
    pluginRoutes: [
      ...routes,
      ['GET', at(CRIB), () => (before ? cribBefore : crib)],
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
      ['GET', at(SHOW), () => show('team', { team: 1003 })],
    ]);
    const team = page.getByTestId('mc-team');
    await expect(team).toContainText('今天也要AC');
    await expect(team).toContainText('Zhejiang University');
    await expect(page.getByTestId('mc-says')).toHaveText('jīn tiān yě yào A C');
    expect(unkeyed).toEqual([]);
    expect(unanswered).toEqual([]);
  });

  test('stays on a picked problem until told to follow the air again', async ({
    page,
  }) => {
    await open(page, [['GET', at(SHOW), () => show('team', { team: 1003 })]]);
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
    await open(page, [['GET', at(SHOW), () => show('team', { team: 1003 })]], {
      before: true,
    });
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
      ['GET', at(SHOW), () => show('team', { team: 1003 })],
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

  test('lists talking points from the public board and opens one in the crib', async ({
    page,
  }) => {
    await open(page, [['GET', at(SHOW), () => show('board')]]);
    await page.getByRole('tab', { name: 'Talking points' }).click();
    const point = page
      .getByRole('list', { name: 'Talking points' })
      .locator('li:not([data-kind="freeze-soon"]) button')
      .first();
    await expect(point).toBeVisible();
    await point.click();
    await expect(
      page.getByRole('button', { name: 'Follow on air' }),
    ).toBeVisible();
    await expect(
      page.getByTestId('mc-team').or(page.getByTestId('mc-problem')),
    ).toBeVisible();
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
