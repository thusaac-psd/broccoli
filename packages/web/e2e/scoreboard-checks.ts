import {
  expect,
  mockApi,
  type MockRoute,
  NOW,
  type Page,
  runClockUntil,
  test,
} from './api';

const UNAVAILABLE = {
  status: 503,
  json: { code: 'SERVICE_UNAVAILABLE', message: 'unavailable' },
};

/** A contest-format plugin whose scoreboard the shared checks open. */
export interface ScoreboardPlugin {
  /** The plugin, which provides the contest type of the same id. */
  plugin: string;
  /** Its scoreboard call for contest 1, as a route glob. */
  board: string;
  /** The route that answers it while the contest runs. */
  live: MockRoute;
}

/** Contest 1, of `plugin`'s type, open for a contestant on `plugin`. */
export async function openScoreboardContest(page: Page, plugin: string) {
  await page.clock.install({ time: NOW });
  await mockApi(page, 'contestant', { plugins: [plugin], contestType: plugin });
}

/**
 * The checks every contest-format plugin's scoreboard passes: a board whose
 * refreshes fail says it is not current and keeps its last rows, and a
 * board opened before the start shows the contest once it starts.
 */
export function scoreboardChecks({ plugin, board, live }: ScoreboardPlugin) {
  test('a live scoreboard whose refreshes fail says it is not current', async ({
    page,
  }) => {
    await openScoreboardContest(page, plugin);
    await page.goto('/contests/1/rankings');
    await expect(page.getByRole('cell', { name: 'Alice' })).toBeVisible();

    await page.route(board, (route) => route.fulfill(UNAVAILABLE));
    await runClockUntil(page, () =>
      expect(page.getByText('Could not refresh')).toBeVisible({
        timeout: 500,
      }),
    );
    await expect(page.getByRole('cell', { name: 'Alice' })).toBeVisible();
  });

  test('a scoreboard opened before the start shows the contest once it starts', async ({
    page,
  }) => {
    await openScoreboardContest(page, plugin);
    let started = false;
    await page.route(board, (route) => {
      if (started) return route.fallback();
      const url = new URL(route.request().url());
      const body = live[2](url, 'contestant', [], {});
      return route.fulfill({
        json: { ...(body as object), phase: 'before', rows: [], rankings: [] },
      });
    });
    await page.goto('/contests/1/rankings');
    await expect(page.getByText(/not started/i).first()).toBeVisible();

    started = true;
    await runClockUntil(page, () =>
      expect(page.getByRole('cell', { name: 'Alice' })).toBeVisible({
        timeout: 500,
      }),
    );
  });
}

export { UNAVAILABLE };
