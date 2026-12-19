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
