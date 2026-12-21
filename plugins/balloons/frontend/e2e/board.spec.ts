import {
  ErrorReply,
  expect,
  mockApi,
  test,
} from '../../../../packages/web/e2e/api';
import { BOARD } from './routes';

const BOARD_PATH =
  /^\/p\/balloons\/api\/plugins\/balloons\/contests\/1\/board$/;

// When every runner's page reads the board at once, at a freeze release, a
// busy server refuses some reads ("busy, retry"): a runner keeps working
// from the board on screen.
test('a board read the server refuses keeps the board on screen with no notice, and the next read fills in', async ({
  page,
}) => {
  let reads = 0;
  await mockApi(page, 'admin', {
    plugins: ['balloons'],
    pluginRoutes: [
      [
        'GET',
        BOARD_PATH,
        () => {
          reads += 1;
          if (reads === 1) return BOARD;
          if (reads === 2) {
            return new ErrorReply(503, {
              code: 'PLUGIN_UNAVAILABLE',
              message:
                'A plugin this request needs is busy; retry in 2 seconds',
            });
          }
          return { ...BOARD, counts: { ...BOARD.counts, waiting: 2 } };
        },
      ],
    ],
  });
  await page.goto('/contests/1/balloons');
  const queue = page.getByRole('tab', { name: /Queue/ });
  await expect(queue).toContainText('1');
  // The next poll is refused.
  await page.clock.runFor(5_000);
  await expect.poll(() => reads).toBeGreaterThanOrEqual(2);
  await expect(queue).toContainText('1');
  await expect(page.getByText('Could not refresh')).toHaveCount(0);
  // It is asked again by itself, and the board moves on.
  await page.clock.runFor(5_000);
  await expect(queue).toContainText('2');
  expect(reads).toBeGreaterThanOrEqual(3);
  await expect(page.getByText('Could not refresh')).toHaveCount(0);
});

// A runner on a tablet has the sidebar beside the list: a carried row's
// buttons keep clear of the balloons they are for.
test('the buttons of a carried row never cover its balloons on a tablet', async ({
  page,
}, info) => {
  test.skip(info.project.name === 'phone', 'a tablet-width check');
  await page.setViewportSize({ width: 820, height: 1180 });
  const problems = [...'ABCDE'].map((label, i) => ({
    problem_id: i + 1,
    label,
    title: `Problem ${label}`,
    color: '#e53935',
    color_name: null,
  }));
  const team = {
    user_id: 7,
    username: 'team7',
    display_name: 'Accepted on First Try',
    room: 'Hall A',
    seat: 'A11',
  };
  await mockApi(page, 'admin', {
    plugins: ['balloons'],
    pluginRoutes: [
      [
        'GET',
        BOARD_PATH,
        () => ({ ...BOARD, problems, counts: { ...BOARD.counts, mine: 2 } }),
      ],
      [
        'GET',
        /\/balloons\/contests\/1\/teams$/,
        () => ({
          data: [
            {
              user_id: 7,
              team,
              balloons: [1, 2].map((problem_id) => ({
                user_id: 7,
                problem_id,
                state: 'claimed',
                first_solve: problem_id === 1,
                solved_at: 0,
                runner_id: 1,
                runner_name: 'Admin',
                claimed_at: 0,
                delivered_at: null,
              })),
              oldest: 0,
              has: [3, 4, 5],
            },
          ],
          pagination: { page: 1, per_page: 20, total: 1, total_pages: 1 },
        }),
      ],
    ],
  });
  await page.goto('/contests/1/balloons');
  await page.getByRole('tab', { name: /Mine/ }).click();
  const row = page.getByRole('listitem').filter({ hasText: 'A11' });
  const giveBack = (await row.getByRole('button').first().boundingBox())!;
  const last = (await row.getByText('E', { exact: true }).boundingBox())!;
  expect(last.x + last.width).toBeLessThanOrEqual(giveBack.x);
});
