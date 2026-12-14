import {
  ErrorReply,
  expect,
  mockApi,
  type MockRoute,
  type Page,
  test,
} from '../../../../packages/web/e2e/api';
import { board, FEED, runs, SHOW, show } from './data';

// The program overlay OBS lays over the broadcast: the director's shot,
// drawn on a transparent 1920×1080 frame from the contest-neutral board and
// run feeds, read with the broadcast key in the address's fragment.

const KEY = 'bk_e2e_secret';
const PAGE = `/screen/contests/1/program#key=${KEY}`;

const at = (path: string) => new RegExp(`^${path.replace(/[/.]/g, '\\$&')}$`);

async function open(page: Page, routes: MockRoute[] = [], address = PAGE) {
  await page.setViewportSize({ width: 1920, height: 1080 });
  const unanswered = await mockApi(page, 'guest', {
    plugins: ['studio'],
    pluginRoutes: routes,
  });
  const keyed: string[] = [];
  const leaked: string[] = [];
  page.on('request', (request) => {
    const url = request.url();
    if (!url.includes('/api/')) return;
    if (url.includes(KEY) || (request.postData() ?? '').includes(KEY)) {
      leaked.push(url);
    }
    if (request.headers()['x-broadcast-key'] === KEY) keyed.push(url);
  });
  await page.goto(address);
  return { unanswered, keyed, leaked };
}

test.describe('program overlay', () => {
  test.skip(
    ({ viewport }) => (viewport?.width ?? 0) < 1000,
    'a 1920×1080 frame',
  );

  test('draws the board, the ticker and the bar over a see-through frame, reading with the key', async ({
    page,
  }) => {
    const { unanswered, keyed, leaked } = await open(page);
    const screen = page.locator('.bc-screen');
    await expect(screen.locator('.board .row')).toHaveCount(12);
    await expect(screen.locator('.board .row').first()).toContainText(
      '炸鸡块不加辣',
    );
    await expect(screen.locator('.ticker .item')).toHaveCount(8);
    await expect(screen.locator('.bar')).toContainText(
      'Spring Training Contest 2026',
    );
    // Four hours left of five; the freeze at minute 240 is three hours off.
    await expect(screen.locator('.bar .clock')).toContainText('4:00:00');
    await expect(screen.locator('.bar .freeze')).toContainText('3:00:00');
    expect(
      await page
        .locator('body')
        .evaluate((el) => getComputedStyle(el).backgroundColor),
    ).toBe('rgba(0, 0, 0, 0)');

    const beat = await page.waitForRequest(/\/broadcast\/heartbeat$/);
    expect(beat.headers()['x-broadcast-key']).toBe(KEY);
    expect(beat.postDataJSON()).toMatchObject({
      source: 'program',
      kind: 'overlay',
      showing: 'board',
      show_version: 1,
    });
    expect(keyed.some((url) => url.includes(`${FEED}/board`))).toBe(true);
    expect(leaked).toEqual([]);
    expect(unanswered).toEqual([]);
  });

  test('while the board holds results back, the ticker names no verdict', async ({
    page,
  }) => {
    await open(page, [
      ['GET', at(`${FEED}/board`), () => board(true)],
      ['GET', at(`${FEED}/runs`), () => runs(true)],
    ]);
    const screen = page.locator('.bc-screen');
    await expect(screen.locator('.bar .freeze.on')).toHaveText('Board frozen');
    await expect(screen.locator('.board .head .frozen')).toBeVisible();
    await expect(screen.locator('.ticker .item .what')).toHaveText(
      Array(8).fill('Submitted'),
    );
    await expect(screen.locator('.board .cell.wait').first()).toBeVisible();
  });

  test('a first solve takes the frame in large type, named from the board', async ({
    page,
  }) => {
    await open(page, [
      ['GET', at(SHOW), () => show('first-solve', { problem: 'F' })],
    ]);
    const card = page.locator('.bc-screen .fs');
    await expect(card.locator('.letter')).toHaveText('F');
    await expect(card.locator('.head')).toHaveText(
      board(false).rows.find((row) => row.cells[5]?.first_solve)!.display_name,
    );
  });

  test('a scene this screen does not know keeps the one on air', async ({
    page,
  }) => {
    let scene = 'board';
    await open(page, [
      ['GET', at(SHOW), () => show(scene, {}, scene === 'board' ? 1 : 2)],
    ]);
    await expect(page.locator('.bc-screen .board')).toBeVisible();
    scene = 'bracket-from-the-future';
    const beat = page.waitForRequest(
      (request) =>
        request.url().endsWith('/broadcast/heartbeat') &&
        request.postDataJSON().show_version === 2,
    );
    await page.clock.runFor(3_500);
    expect((await beat).postDataJSON().showing).toBe('board');
    await expect(page.locator('.bc-screen .board')).toBeVisible();
  });

  test('a screen opened while the show is held keeps the first data it reads', async ({
    page,
  }) => {
    let solved = false;
    await open(page, [
      ['GET', at(SHOW), () => ({ ...show('board'), held: true })],
      [
        'GET',
        at(`${FEED}/board`),
        () => {
          const live = board(false);
          if (solved) live.rows[0]!.display_name = 'Renamed after the hold';
          return live;
        },
      ],
    ]);
    const first = page.locator('.bc-screen .board .row').first();
    await expect(first).toContainText('炸鸡块不加辣');
    solved = true;
    await page.waitForRequest((request) => request.url().endsWith('/board'));
    await page.clock.runFor(5_000);
    await expect(first).toContainText('炸鸡块不加辣');
  });

  test('#check says what the screen found, never the key', async ({ page }) => {
    const beat = page.waitForRequest(/\/broadcast\/heartbeat$/);
    await open(page, [], `${PAGE}&check`);
    const check = page.locator('.bc-screen .check');
    await expect(check.locator('.line.ok')).toHaveCount(6);
    // A check card reports as one, never as the overlay its address names,
    // so it cannot keep a dead program overlay looking live.
    expect((await beat).postDataJSON()).toMatchObject({
      kind: 'check',
      showing: 'check',
    });
    await expect(check).toContainText('Accepted');
    await expect(check).not.toContainText(KEY);
  });

  test('#check names a refused key', async ({ page }) => {
    await open(
      page,
      [
        [
          'GET',
          at(SHOW),
          () =>
            new ErrorReply(403, {
              code: 'BROADCAST_KEY_REJECTED',
              message: '',
            }),
        ],
      ],
      `${PAGE}&check`,
    );
    await expect(page.locator('.bc-screen .check')).toContainText(
      'Refused: revoked, or a key of another contest',
    );
  });
});
