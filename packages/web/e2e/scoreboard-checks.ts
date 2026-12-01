import { readFile } from 'node:fs/promises';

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
  /**
   * The lines of the CSV the page exports from the table the board
   * publishes for `live`: the header, then one line per entry.
   */
  exported: readonly string[];
}

/** The rankings page's button that exports the published table. */
export const exportButton = (page: Page) =>
  page.getByRole('button', { name: 'Export CSV' });

/** The CSV the rankings page downloads from its export button. */
export async function exportedCsv(page: Page): Promise<string> {
  const download = page.waitForEvent('download');
  await exportButton(page).click();
  const file = await download;
  expect(file.suggestedFilename()).toBe('contest-1-scoreboard.csv');
  return readFile((await file.path())!, 'utf8');
}

/** Contest 1, of `plugin`'s type, open for a contestant on `plugin`. */
export async function openScoreboardContest(page: Page, plugin: string) {
  await page.clock.install({ time: NOW });
  await mockApi(page, 'contestant', { plugins: [plugin], contestType: plugin });
}

/**
 * The checks every contest-format plugin's scoreboard passes: a board whose
 * refreshes fail says it is not current and keeps its last rows, a board
 * opened before the start shows the contest once it starts, and the page
 * exports as CSV the table the board publishes.
 */
export function scoreboardChecks({
  plugin,
  board,
  live,
  exported,
}: ScoreboardPlugin) {
  test('the scoreboard exports as CSV the table it publishes', async ({
    page,
  }) => {
    await openScoreboardContest(page, plugin);
    await page.goto('/contests/1/rankings');
    await expect(page.getByRole('cell', { name: 'Alice' })).toBeVisible();
    expect(await exportedCsv(page)).toBe(`\uFEFF${exported.join('\r\n')}\r\n`);
  });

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
