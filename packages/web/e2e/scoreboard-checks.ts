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
import { listedPage } from './listed';
import { liveViewChecks } from './live';
import { askedBy } from './viewers';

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
  // A board hears `<plugin>.board` after each result; its reads are spread
  // over a whole board poll, drawn here at once.
  liveViewChecks([
    {
      name: `the ${plugin} board`,
      viewer: 'contestant',
      path: '/contests/1/rankings',
      served: { plugins: [plugin], contestType: plugin },
      reads: live[1],
      change: { topic: `${plugin}.board`, contest: 1 },
      pollsWithinMs: 40_000,
      random: 0,
      // SHARED_BOARD_TURNOVER_MS: it waits out the server's shared copy.
      delayMs: 2_500,
    },
  ]);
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
      const body = live[2](url, 'contestant', [], {}, askedBy(route.request()));
      const none = { page: 1, per_page: 50, total: 0, total_pages: 0 };
      return route.fulfill({
        json: {
          ...(body as object),
          phase: 'before',
          rows: [],
          rankings: [],
          pagination: none,
          pinned: null,
          list_version: 'empty',
        },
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

  test('a crowded scoreboard shows a page at a time, keeps the viewer in sight and finds anyone by name', async ({
    page,
  }) => {
    await openScoreboardContest(page, plugin);
    await page.route(board, (route) => {
      const url = new URL(route.request().url());
      return route.fulfill({
        json: crowded(
          live[2](
            new URL(url.pathname, url),
            'contestant',
            [],
            {},
            askedBy(route.request()),
          ),
          url,
          250,
          90,
        ),
      });
    });
    await page.goto('/contests/1/rankings');

    const table = page.getByRole('table');
    await expect(
      table.getByRole('cell', { name: 'Team 1', exact: true }),
    ).toBeVisible();
    await expect(
      table.getByRole('cell', { name: 'Team 51', exact: true }),
    ).toHaveCount(0);
    await expect(
      page.getByRole('navigation', { name: 'Pagination' }),
    ).toContainText('1–50 of 250');
    // The viewer, 90th, is pinned above the first page.
    await expect(table.getByRole('row', { name: /Alice/ })).toHaveCount(1);
    await expect(
      table.getByRole('row', { name: /Alice/ }),
    ).toHaveAccessibleDescription('Your row');

    await page.getByRole('button', { name: 'Next' }).click();
    await expect(
      table.getByRole('cell', { name: 'Team 51', exact: true }),
    ).toBeVisible();
    await expect(table.getByRole('row', { name: /Alice/ })).toHaveCount(1);
    // The export holds the whole board, every page of it.
    const lines = (await exportedCsv(page)).trim().split('\r\n');
    expect(lines).toHaveLength(251);

    await page
      .getByRole('searchbox', { name: 'Find a contestant' })
      .fill('team 119');
    await expect(
      table.getByRole('cell', { name: 'Team 119', exact: true }),
    ).toBeVisible();
    await expect(
      table.getByRole('cell', { name: 'Team 1', exact: true }),
    ).toHaveCount(0);

    await page
      .getByRole('searchbox', { name: 'Find a contestant' })
      .fill('nobody');
    await expect(
      page.getByText('No contestant matches “nobody”.'),
    ).toBeVisible();
  });
}

/**
 * The page `url` asks for of `body`'s first page (its entries `rows` or
 * `rankings`) grown to `count` copies of its first, "Team 1" to "Team N",
 * with the viewer Alice at `viewerRank`, as the server pages it.
 */
function crowded(
  body: unknown,
  url: URL,
  count: number,
  viewerRank: number,
): unknown {
  const board = body as Record<string, unknown>;
  const key = 'rows' in board ? 'rows' : 'rankings';
  const [viewer] = board[key] as Record<string, unknown>[];
  const entries = Array.from({ length: count }, (_, i) => {
    const rank = i + 1;
    if (rank === viewerRank) return { ...viewer, rank };
    return {
      ...viewer,
      rank,
      user_id: 1000 + rank,
      username: `team${rank}`,
      display_name: `Team ${rank}`,
    };
  });
  return listedPage({ ...board, [key]: entries }, url, key);
}

export { UNAVAILABLE };
