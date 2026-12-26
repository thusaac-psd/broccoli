import {
  expect,
  mockApi,
  type MockRoute,
  NOW,
  type Page,
  test,
} from '../../../../packages/web/e2e/api';
import type { SlateList, Venue } from '../src/contract.gen';
import { board, broadcastKey, FEED, feeds, servePictures, show } from './data';
import { serveRelay } from './relay';
import { keyOf, studio } from './studio';

// Venue screens: a screen with no key shows a code, picks up its own key
// once it is paired and shows its name, then what its group shows; and the
// Screens page pairs a screen by its code and forgets one, revoking its key.

const KEY = keyOf('display', 'hall');
const at = (path: string) => new RegExp(`^${path.replace(/[/.]/g, '\\$&')}$`);
const HELLO = '/p/studio/api/plugins/studio/venue/hello';
const CODE = '7K3-M9Q';

/** The studio's side of one screen. */
class FakeScreen {
  paired = false;
  /** What its group shows. */
  shot: { scene: string; params: Record<string, unknown> } = {
    scene: 'board',
    params: {},
  };
  /** Its group follows the program instead. */
  followsProgram = false;
  /** Its key went out with an answer already. */
  given = false;
  asked = 0;
  hello() {
    this.asked += 1;
    if (!this.paired) {
      return {
        token: 'screen-secret',
        id: 4,
        name: null,
        code: CODE,
        showing: null,
        key: null,
        identify_ms: 0,
        contest_title: null,
      };
    }
    const key = this.given ? null : KEY;
    this.given = true;
    return {
      token: 'screen-secret',
      id: 4,
      name: 'Left projector',
      code: null,
      showing: this.followsProgram
        ? { kind: 'program' }
        : { kind: 'shot', shot: this.shot },
      key,
      identify_ms: key ? 10_000 : 0,
      contest_title: 'Finals',
    };
  }
}

async function openScreen(
  page: Page,
  screen: FakeScreen,
  locale = 'en',
  extra: MockRoute[] = [],
) {
  await page.setViewportSize({ width: 1280, height: 720 });
  await page.addInitScript((lang) => {
    if (lang !== 'en') localStorage.setItem('broccoli-locale', lang);
  }, locale);
  const routes: MockRoute[] = [
    ...extra,
    ['POST', at(HELLO), () => screen.hello()],
    studio('GET /show', () => show('board')),
    ['GET', at(`${FEED}/board`), () => board(false)],
  ];
  await mockApi(page, 'guest', { plugins: ['studio'], pluginRoutes: routes });
  await servePictures(page, KEY);
  const keyed: string[] = [];
  const leaked: string[] = [];
  page.on('request', (request) => {
    const url = request.url();
    if (url.includes(KEY) || url.includes('screen-secret')) leaked.push(url);
    if (request.headers()['x-broadcast-key'] === KEY) keyed.push(url);
  });
  await page.goto('/screen/contests/1/venue');
  return { keyed, leaked };
}

test.describe('venue screen', () => {
  for (const whileHeld of [false, true]) {
    test(`while the contest runs, a team focus and a split play webcams in the hall, never a screen${whileHeld ? ', even with screens let on air while results are hidden' : ''}`, async ({
      page,
    }) => {
      const relay = 'http://relay.test:8889';
      const rows = board(true).rows;
      const screen = new FakeScreen();
      screen.paired = true;
      screen.shot = {
        scene: 'team',
        params: { team: rows[0]!.user_id, view: 'screen' },
      };
      const offers = await serveRelay(page, relay, KEY);
      await openScreen(page, screen, 'en', [
        ['GET', at(`${FEED}/board`), () => board(true)],
        studio('GET /feeds', () =>
          feeds({
            relay_url: relay,
            tokens_enforced: true,
            screens_while_held: whileHeld,
          }),
        ),
      ]);
      await expect(page.locator('.bc-screen .focusbar')).toBeVisible();
      await expect.poll(() => offers.length).toBeGreaterThan(0);
      screen.shot = {
        scene: 'split',
        params: { teams: rows.slice(4, 8).map((r) => r.user_id) },
      };
      screen.given = false;
      await page.reload();
      await expect(page.locator('.bc-screen .split .feed')).toHaveCount(4);
      await expect.poll(() => new Set(offers.map((o) => o.path)).size).toBe(5);
      expect(offers.every((o) => o.path.endsWith('/cam/whep'))).toBe(true);
    });
  }

  test('following the program through a replay, shows the team and the REPLAY mark, never the clip', async ({
    page,
  }) => {
    const relay = 'http://relay.test:8889';
    const team = board(false).rows[1]!;
    const screen = new FakeScreen();
    screen.paired = true;
    screen.followsProgram = true;
    const asked: string[] = [];
    page.on('request', (request) => asked.push(request.url()));
    await openScreen(page, screen, 'en', [
      studio('GET /show', () => ({
        ...show('replay', {
          team: team.user_id,
          verdict_at_ms: NOW - 10_000,
        }),
        replay: { at_ms: NOW - 1_000, back: { scene: 'board', params: {} } },
      })),
      studio('GET /feeds', () =>
        feeds({ relay_url: relay, tokens_enforced: true }),
      ),
    ]);
    const frame = page.locator('.bc-screen[data-scene="replay"]');
    await expect(frame.getByTestId('replay-mark')).toHaveText('REPLAY');
    await expect(frame.locator('.focusbar .name')).toHaveText(
      team.display_name,
    );
    // The hall sees the team photo where the stream plays the clip.
    await expect(frame.locator('.feed .fallback img')).toBeVisible();
    await expect(frame.getByTestId('replay-clip')).toHaveCount(0);
    expect(asked.some((url) => /replay\/(token|end)/.test(url))).toBe(false);
  });

  test('following the program, keeps the standings it had when the show was held', async ({
    page,
  }) => {
    const screen = new FakeScreen();
    screen.paired = true;
    screen.followsProgram = true;
    let held = false;
    let renamed = false;
    await openScreen(page, screen, 'en', [
      studio('GET /show', () => ({ ...show('board'), held })),
      [
        'GET',
        at(`${FEED}/board`),
        () => {
          const live = board(false);
          if (renamed) live.rows[0]!.display_name = 'Renamed after the hold';
          return live;
        },
      ],
    ]);
    const first = page.locator('.bc-screen .board .row').first();
    await expect(first).toContainText('炸鸡块不加辣');
    const read = async (path: string) => {
      const answer = page.waitForResponse((r) => r.url().endsWith(path));
      await page.clock.runFor(5_000);
      await answer;
    };
    held = true;
    await read('/show');
    renamed = true;
    await read('/board');
    await page.clock.runFor(1_000);
    await expect(first).toContainText('炸鸡块不加辣');
    // Released, it follows the contest again.
    held = false;
    await page.clock.runFor(5_000);
    await expect(first).toContainText('Renamed after the hold');
  });

  test('moved to the program while the show is held, shows the standings the stream holds', async ({
    page,
  }) => {
    const screen = new FakeScreen();
    screen.paired = true;
    let held = false;
    let renamed = false;
    await openScreen(page, screen, 'en', [
      studio('GET /show', () => ({ ...show('board'), held })),
      [
        'GET',
        at(`${FEED}/board`),
        () => {
          const live = board(false);
          if (renamed) live.rows[0]!.display_name = 'Renamed after the hold';
          return live;
        },
      ],
    ]);
    const first = page.locator('.bc-screen .board .row').first();
    await expect(first).toContainText('炸鸡块不加辣');
    const answer = page.waitForResponse((r) => r.url().endsWith('/show'));
    held = true;
    await page.clock.runFor(5_000);
    await answer;
    // On a shot of its own it follows the contest, held or not.
    renamed = true;
    await page.clock.runFor(5_000);
    await expect(first).toContainText('Renamed after the hold');
    screen.followsProgram = true;
    await page.clock.runFor(5_000);
    await expect(first).toContainText('炸鸡块不加辣');
  });

  test('shows a code, then its name and its group’s item once paired', async ({
    page,
  }) => {
    const screen = new FakeScreen();
    const { keyed, leaked } = await openScreen(page, screen);
    await expect(page.getByTestId('venue-code')).toHaveText(CODE);
    // Its QR opens the Screens page with the code filled in.
    await expect(
      page.locator('[data-testid="venue-pairing"] svg[data-qr]'),
    ).toHaveAttribute(
      'data-qr',
      /\/contests\/1\/studio\/screens\?code=7K3-M9Q$/,
    );
    // Nothing is read with a key while it waits.
    expect(keyed).toEqual([]);

    screen.paired = true;
    await page.clock.runFor(4_000);
    await expect(page.getByTestId('venue-name')).toHaveText('Left projector');
    await expect(page.locator('.bc-screen')).toBeVisible();
    await expect.poll(() => keyed.length).toBeGreaterThan(0);
    expect(
      await page.evaluate(() => localStorage.getItem('broccoli-venue-key-1')),
    ).toBe(KEY);
    // The name goes after its few seconds; the key stays, given once.
    await page.clock.runFor(16_000);
    await expect(page.getByTestId('venue-name')).toHaveCount(0);
    await expect(page.locator('.bc-screen')).toBeVisible();
    // The key and the secret never ride in an address.
    expect(leaked).toEqual([]);
  });

  test('reports to the studio under a name the host takes, whatever staff called it', async ({
    page,
  }) => {
    const screen = new FakeScreen();
    screen.paired = true;
    const beat = page.waitForRequest(/\/broadcast\/heartbeat$/);
    await openScreen(page, screen);
    expect((await beat).postDataJSON()).toMatchObject({
      source: 'venue@4',
      kind: 'venue',
      watched: true,
    });
  });

  test('a forgotten screen drops its key and shows a new code', async ({
    page,
  }) => {
    const screen = new FakeScreen();
    screen.paired = true;
    await openScreen(page, screen);
    await expect(page.locator('.bc-screen')).toBeVisible();
    screen.paired = false;
    await page.clock.runFor(15_000);
    await expect(page.getByTestId('venue-code')).toHaveText(CODE);
    expect(
      await page.evaluate(() => localStorage.getItem('broccoli-venue-key-1')),
    ).toBeNull();
  });
});

/** The venue as the mocked studio keeps it. */
class FakeVenue {
  /** The contest's slates, and the one the lobby TV shows instead of a hold. */
  slates: SlateList['slates'] = [];
  lobbySlate: number | null = null;
  revoked: number[] = [];
  forgotten: number[] = [];
  paired = 0;
  read(): Venue {
    const seen = Date.parse('2026-06-01T09:59:58Z');
    return {
      version: 1,
      plan: {
        groups: [
          { id: 'hall', name: '', item: { kind: 'program' } },
          { id: 'lobby', name: '', item: { kind: 'program' } },
          { id: 'teams', name: '', item: { kind: 'program' } },
        ],
      },
      screens: [
        {
          id: 1,
          name: 'Left projector',
          group: 'hall',
          item: null,
          code: null,
          paired_at_ms: seen - 60_000,
          seen_at_ms: seen,
          report: {
            width: 1920,
            height: 1080,
            live: true,
            showing: 'board',
            fault: null,
          },
          agent:
            'Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0 Safari/537.36',
          key_id: 21,
          key_waiting: false,
        },
        {
          id: 2,
          name: 'Lobby TV',
          group: 'lobby',
          item: {
            kind: 'shot',
            shot:
              this.lobbySlate === null
                ? { scene: 'hold', params: {} }
                : { scene: 'slate', params: { slate: this.lobbySlate } },
          },
          code: null,
          paired_at_ms: seen - 60_000,
          seen_at_ms: seen - 120_000,
          report: {
            width: 3840,
            height: 2160,
            live: false,
            showing: 'hold',
            fault: null,
          },
          agent: 'Mozilla/5.0 (Windows NT 10.0) Chrome/131.0',
          key_id: 22,
          key_waiting: false,
        },
        {
          id: 3,
          name: null,
          group: null,
          item: null,
          code: CODE,
          paired_at_ms: null,
          seen_at_ms: seen,
          report: {
            width: 1280,
            height: 800,
            live: false,
            showing: 'code',
            fault: null,
          },
          agent: 'Mozilla/5.0 (X11; Linux x86_64) Firefox/133.0',
          key_id: null,
          key_waiting: false,
        },
      ],
    };
  }
}

async function openPage(
  page: Page,
  venue: FakeVenue,
  locale = 'en',
  query = '',
) {
  await page.setViewportSize({ width: 1280, height: 800 });
  await page.addInitScript((lang) => {
    if (lang !== 'en') localStorage.setItem('broccoli-locale', lang);
  }, locale);
  const routes: MockRoute[] = [
    studio('GET /venue', () => venue.read()),
    studio('POST /venue/pair', () => {
      venue.paired += 1;
      return { id: 3 };
    }),
    studio('DELETE /venue/screens/{screen_id}', (url) => {
      venue.forgotten.push(Number(url.pathname.split('/').pop()));
      return { key_id: 22 };
    }),
    [
      'POST',
      /^\/contests\/1\/broadcast-keys$/,
      () => ({ key: KEY, broadcast_key: broadcastKey(30, 'screen') }),
    ],
    [
      'POST',
      /^\/contests\/1\/broadcast-keys\/\d+\/revoke$/,
      (url) => {
        venue.revoked.push(Number(url.pathname.split('/').at(-2)));
        return broadcastKey(30, 'screen', true);
      },
    ],
    ['GET', /^\/contests\/1\/broadcast-keys$/, () => ({ keys: [] })],
    ['GET', /^\/contests\/1\/broadcast\/sources$/, () => ({ sources: [] })],
    studio('GET /slates', () => ({ slates: venue.slates, max: 50 })),
  ];
  await mockApi(page, 'admin', { plugins: ['studio'], pluginRoutes: routes });
  await page.goto(`/contests/1/studio/screens${query}`);
  await expect(page.getByTestId('venue-screens')).toBeVisible();
}

test.describe('screens page', () => {
  test('a scanned code arrives filled in', async ({ page }) => {
    await openPage(page, new FakeVenue(), 'en', '?code=7K3-M9Q');
    await expect(page.getByLabel('Code')).toHaveValue('7K3-M9Q');
    await expect(page.getByTestId('venue-match')).toContainText('Firefox 133');
  });

  test('pairs a screen by its code and forgets one, revoking its key', async ({
    page,
  }) => {
    const venue = new FakeVenue();
    await openPage(page, venue);
    await expect(page.getByTestId('venue-standing').first()).toHaveText('Live');
    await expect(page.getByTestId('venue-standing').nth(1)).toHaveText(
      'Silent',
    );

    await page.getByLabel('Code').fill('7k3 m9q');
    await expect(page.getByTestId('venue-match')).toContainText(
      'Firefox 133, Linux, 1280×800',
    );
    await page.getByLabel('Name').fill('Right projector');
    await page.getByRole('button', { name: 'Pair', exact: true }).click();
    await expect(page.getByText('Right projector is paired')).toBeVisible();
    expect(venue.paired).toBe(1);

    await page.getByRole('button', { name: 'Actions for Lobby TV' }).click();
    await page.getByRole('menuitem', { name: 'Forget' }).click();
    await page
      .getByRole('dialog')
      .getByRole('button', { name: 'Forget' })
      .click();
    await expect.poll(() => venue.revoked).toContain(22);
    expect(venue.forgotten).toEqual([2]);
  });

  test('names the slate a screen shows, and says when it was deleted', async ({
    page,
  }) => {
    const venue = new FakeVenue();
    venue.lobbySlate = 3;
    venue.slates = [
      {
        id: 3,
        name: 'Welcome',
        version: 1,
        changed_at_ms: 0,
        changed_by: 'admin',
        pictures: [],
      },
    ];
    await openPage(page, venue);
    const shows = page.getByRole('combobox', { name: 'What Lobby TV shows' });
    await expect(shows).toHaveText('Welcome');
    venue.slates = [];
    await page.reload();
    await expect(shows).toHaveText('Deleted slate: shows Program');
  });

  test('copies the screen address on a page with no clipboard API', async ({
    page,
  }) => {
    await page.addInitScript(() => {
      Object.defineProperty(navigator, 'clipboard', { value: undefined });
    });
    await openPage(page, new FakeVenue());
    await page.getByRole('button', { name: 'Screen address' }).click();
    const copied = page.evaluate(
      () =>
        new Promise<string>((resolve) =>
          document.addEventListener('copy', () =>
            resolve(
              (document.activeElement as HTMLTextAreaElement | null)?.value ??
                '',
            ),
          ),
        ),
    );
    await page.getByRole('button', { name: 'Copy address' }).click();
    expect(await copied).toMatch(/\/screen\/contests\/1\/venue$/);
    await expect(page.getByText('Address copied.')).toBeVisible();
  });

  test('looks right in English and Chinese', async ({ page }, info) => {
    test.skip(info.project.name !== 'desktop');
    for (const locale of ['en', 'zh-CN']) {
      const venue = new FakeVenue();
      await openPage(page, venue, locale);
      await page.getByRole('switch').click();
      await page.screenshot({
        path: `test-results/venue-screens-${locale}.png`,
      });
      const screen = new FakeScreen();
      await openScreen(page, screen, locale);
      await expect(page.getByTestId('venue-code')).toBeVisible();
      await page.screenshot({
        path: `test-results/venue-pairing-${locale}.png`,
      });
    }
  });
});
