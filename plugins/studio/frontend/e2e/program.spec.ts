import { readFileSync } from 'node:fs';

import {
  ErrorReply,
  expect,
  mockApi,
  type MockRoute,
  NOW,
  type Page,
  test,
} from '../../../../packages/web/e2e/api';
import type { NextFeeds, Show, Slate, StoredSlate } from '../src/contract.gen';
import { leaderLines, problemBars, scoreSpread } from '../src/slate/charts';
import { instantiate, TEMPLATES } from '../src/slate/templates';
import {
  board,
  ceremony,
  climbed,
  CUTOUT,
  DARK_CUTOUT,
  FEED,
  FEED_TOKEN,
  feeds,
  floor,
  LOGO,
  logoHash,
  ON_NAVY,
  photoHash,
  runs,
  servePictures,
  SHOW,
  show,
} from './data';
import { serveRelay as serveFakeRelay } from './relay';
import { keyOf, studio } from './studio';

// The program overlay OBS lays over the broadcast: the director's shot,
// drawn on a transparent 1920×1080 frame from the contest-neutral board and
// run feeds, read with the broadcast key in the address's fragment.

const KEY = keyOf('overlay', 'obs');
const PAGE = `/screen/contests/1/program#key=${KEY}`;

const at = (path: string) => new RegExp(`^${path.replace(/[/.]/g, '\\$&')}$`);

const RELAY = 'http://relay.test:8889';

/** Waits for the shot's way in to finish, so a screenshot shows it whole. */
/** A `#rrggbb` colour as computed styles write it. */
const hexToRgb = (hex: string) =>
  `rgb(${[1, 3, 5].map((i) => parseInt(hex.slice(i, i + 2), 16)).join(', ')})`;

/** Waits out every running animation on air, so a leaving scene has gone. */
const settled = (page: Page) =>
  page.locator('.bc-screen').evaluate((el) =>
    Promise.all(
      el
        .getAnimations({ subtree: true })
        .filter((a) => a.effect?.getTiming().iterations !== Infinity)
        .map((a) => a.finished),
    ).then(() => {}),
  );

const serveRelay = (
  page: Page,
  refuse?: number | ((path: string) => boolean),
  arrives?: (offer: string) => string,
) => serveFakeRelay(page, RELAY, KEY, refuse, arrives);

/** `team`'s shot as the overlay is told it goes on air next. */
const nextTeam = (team: number): NextFeeds => ({
  scene: 'team',
  teams: [team],
});

async function open(
  page: Page,
  routes: MockRoute[] = [],
  address = PAGE,
  failPictures = new Set<string>(),
  art: Record<string, Buffer> = {},
  dateFollowsClock = false,
  translations: Record<string, Record<string, string>> = {},
) {
  await page.setViewportSize({ width: 1920, height: 1080 });
  const unanswered = await mockApi(page, 'guest', {
    plugins: ['studio'],
    pluginRoutes: routes,
    dateFollowsClock,
    translations,
  });
  const pictures = await servePictures(page, KEY, failPictures);
  // Broadcast pictures for slates, answered only with the key.
  const artwork: boolean[] = [];
  await page.route(
    /\/api\/v1\/contests\/1\/broadcast-assets\/[0-9a-f]{64}$/,
    (route) => {
      const keyed = route.request().headers()['x-broadcast-key'] === KEY;
      artwork.push(keyed);
      if (!keyed) return route.fulfill({ status: 404, json: {} });
      const hash = route.request().url().split('/').pop()!;
      if (failPictures.has(hash)) {
        return route.fulfill({ status: 503, json: {} });
      }
      return route.fulfill({
        body: art[hash] ?? LOGO,
        contentType: 'image/png',
      });
    },
  );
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
  return { unanswered, keyed, leaked, pictures, artwork };
}

test.describe('program overlay', () => {
  // The fake relay answers each offer in the page; one still answering when
  // a check ends is dropped, not reported.
  test.afterEach(({ page }) => page.unrouteAll({ behavior: 'ignoreErrors' }));
  test.skip(
    ({ viewport }) => (viewport?.width ?? 0) < 1000,
    'a 1920×1080 frame',
  );

  test('draws the board, the ticker and the bar over a see-through frame, reading with the key', async ({
    page,
  }) => {
    const { unanswered, keyed, leaked } = await open(page);
    const screen = page.locator('.bc-screen');
    await expect(screen.locator('.board .row:not([aria-hidden])')).toHaveCount(
      13,
    );
    await expect(
      screen.locator('.board .row:not([aria-hidden])').first(),
    ).toContainText('炸鸡块不加辣');
    await expect(screen.locator('.ticker .item')).toHaveCount(8);
    // The rows fill the frame down to a 24 px gap over the bar.
    const board = await screen.locator('.board').boundingBox();
    const bar = await screen.locator('.bar').boundingBox();
    expect(bar!.y - (board!.y + board!.height)).toBeGreaterThanOrEqual(24);
    expect(bar!.y - (board!.y + board!.height)).toBeLessThan(24 + 64);
    // Each run names its team's place and count from the public board.
    const first = screen.locator('.ticker .item').first();
    await expect(first.locator('.rank')).not.toHaveText('');
    await expect(first.locator('.count')).toHaveText(/^\d+ solved$/);
    await expect(screen.locator('.bar')).toContainText(
      'Spring Training Contest 2026',
    );
    // Four hours left of five; the freeze at minute 240 is three hours off.
    // The bar's make-up may still be dissolving in as the board arrives.
    await expect(screen.locator('.bar .fade.in .clock')).toContainText(
      '4:00:00',
    );
    await expect(screen.locator('.bar .fade.in .freeze')).toContainText(
      '3:00:00',
    );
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

  test('with no runs yet the ticker draws nothing, not a bare head', async ({
    page,
  }) => {
    await open(page, [
      ['GET', at(`${FEED}/runs`), () => ({ held_back: false, runs: [] })],
    ]);
    const screen = page.locator('.bc-screen');
    await expect(screen.locator('.board .row:not([aria-hidden])')).toHaveCount(
      13,
    );
    await expect(screen.locator('.ticker')).toHaveCount(0);
  });

  test('a ticker row gives the team the whole width, the verdict and count under it', async ({
    page,
  }) => {
    const long = '清华大学紫荆一队';
    const feed = runs(false);
    for (const run of feed.runs) run.display_name = long;
    await open(page, [['GET', at(`${FEED}/runs`), () => feed]]);
    const item = page.locator('.bc-screen .ticker .item').nth(1);
    await expect(item.locator('.name')).toHaveText(long);
    // The whole name fits on its own line.
    const cut = await item
      .locator('.name')
      .evaluate((el) => el.scrollWidth > el.clientWidth);
    expect(cut).toBe(false);
    const [name, line, box] = await Promise.all([
      item.locator('.name').boundingBox(),
      item.locator('.line').boundingBox(),
      item.boundingBox(),
    ]);
    expect(line!.y).toBeGreaterThanOrEqual(name!.y + name!.height - 1);
    expect(line!.y + line!.height).toBeLessThanOrEqual(box!.y + box!.height);
  });

  test('a full ticker ends above a three-line danmaku in its column', async ({
    page,
  }) => {
    const text = '这道题我们队想了一个小时终于想出来了，'.repeat(4);
    await open(page, [
      studio('GET /show', () =>
        show('board', { chat: { msg_id: 'm1', name: '小明', text } }),
      ),
    ]);
    const screen = page.locator('.bc-screen');
    await expect(screen.locator('.ticker .item')).toHaveCount(8);
    await expect(screen.locator('.chat')).toBeVisible();
    const [ticker, chat] = await Promise.all([
      screen.locator('.ticker').boundingBox(),
      screen.locator('.chat').boundingBox(),
    ]);
    expect(ticker!.y + ticker!.height).toBeLessThanOrEqual(chat!.y);
  });

  test('while the board holds results back, the ticker names no verdict', async ({
    page,
  }) => {
    await open(page, [
      ['GET', at(`${FEED}/board`), () => board(true)],
      ['GET', at(`${FEED}/runs`), () => runs(true)],
    ]);
    const screen = page.locator('.bc-screen');
    await expect(screen.locator('.bar .fade.in .freeze.on')).toHaveText(
      'Board frozen',
    );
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
      studio('GET /show', () => show('first-solve', { problem: 'F' })),
    ]);
    const card = page.locator('.bc-screen .fs');
    await expect(card.locator('.letter')).toHaveText('F');
    await expect(card.locator('.head')).toHaveText(
      board(false).rows.find((row) => row.cells[5]?.first_solve)!.display_name,
    );
  });

  for (const locale of ['en', 'zh-CN']) {
    test(`a danmaku the director took sits over the bar as plain text, and leaves after twelve seconds (${locale})`, async ({
      page,
    }, info) => {
      await page.addInitScript((lang) => {
        if (lang !== 'en') localStorage.setItem('broccoli-locale', lang);
      }, locale);
      const chat = {
        msg_id: 'm1',
        name: '今天也要AC的粉丝',
        text: '<i>C 题</i> 这个做法太妙了，学到了！',
      };
      let onAirAt = NOW;
      await open(page, [
        studio('GET /show', () => ({
          ...show('board', { chat }),
          on_air_at_ms: onAirAt,
        })),
      ]);
      const strap = page.locator('.bc-screen .chat');
      await expect(strap.locator('.said')).toHaveText(chat.text);
      await expect(strap.locator('.name')).toHaveText(chat.name);
      await expect(strap.locator('i')).toHaveCount(0);
      await page.evaluate(() => document.fonts.ready);
      await page.screenshot({ path: info.outputPath(`danmaku-${locale}.png`) });
      // Taken longer ago than it stays: the next read of the show drops it.
      onAirAt = NOW - 13_000;
      await expect(strap).toHaveCount(0, { timeout: 10_000 });
      await expect(page.locator('.bc-screen .board')).toBeVisible();
    });
  }

  test('a team card draws the team from the board, its pictures read with the key', async ({
    page,
  }) => {
    const team = board(false).rows[3]!;
    const { pictures, leaked, unanswered } = await open(page, [
      studio('GET /show', () => show('team', { team: team.user_id })),
    ]);
    const card = page.locator('.bc-screen .tc');
    await expect(card.locator('.name')).toHaveText(team.display_name);
    await expect(card.locator('.rank .v')).toHaveText('4');
    await expect(card.locator('.school')).toContainText(team.organization);
    await expect(card.locator('.members')).toHaveText(team.members.join(' · '));
    await expect(card.locator('.score')).toContainText(String(team.solved));
    await expect(card.locator('.tile')).toHaveCount(13);
    // The photo and the logo come from object URLs, never an address that
    // could carry the key.
    await expect(card.locator('img.photo')).toHaveAttribute('src', /^blob:/);
    await expect(card.locator('img.logo')).toHaveAttribute('src', /^blob:/);
    expect(
      await card
        .locator('img.photo')
        .evaluate((img: HTMLImageElement) => img.naturalWidth),
    ).toBe(320);
    expect(pictures.every((read) => read.keyed)).toBe(true);
    // Each picture is read once, however many teams share it.
    const hashes = pictures.map((read) => read.hash);
    expect(new Set(hashes).size).toBe(hashes.length);
    expect(hashes).toContain(logoHash(3));
    expect(hashes).toContain(photoHash(3));
    expect(leaked).toEqual([]);
    expect(unanswered).toEqual([]);
    const beat = await page.waitForRequest(/\/broadcast\/heartbeat$/);
    expect(beat.postDataJSON().showing).toBe(`team:${team.user_id}`);
  });

  test('a team card shows only the team’s own runs, and no verdict while results are held', async ({
    page,
  }) => {
    const feed = runs(true);
    const team = feed.runs[2]!.user_id;
    const own = feed.runs.filter((run) => run.user_id === team);
    // Thirteen problems leave room for two runs under a photo, four without.
    const shown = Math.min(own.length, photoHash(team - 1000) ? 2 : 4);
    await open(page, [
      studio('GET /show', () => show('team', { team })),
      ['GET', at(`${FEED}/board`), () => board(true)],
      ['GET', at(`${FEED}/runs`), () => feed],
    ]);
    const card = page.locator('.bc-screen .tc');
    await expect(card.locator('.runs .item')).toHaveCount(shown);
    await expect(card.locator('.runs .what')).toHaveText(
      Array(shown).fill('Submitted'),
    );
    await expect(card.locator('.score .frozen')).toBeVisible();
  });

  test("a team card draws the team's whole history on its timeline, held runs held", async ({
    page,
  }) => {
    const latest = runs(true);
    const team = latest.runs[2]!.user_id;
    // The team's own read reaches past the latest runs: 30 runs, the last
    // ones in the freeze and held.
    const history = {
      held_back: true,
      runs: Array.from({ length: 30 }, (_, i) => ({
        ...latest.runs[2]!,
        id: 9000 - i,
        contest_seconds: 3600 * 4 - i * 400,
        ...(i < 5
          ? { status: 'pending', accepted: undefined, verdict: undefined }
          : {
              status: 'judged',
              accepted: i % 4 === 0,
              verdict: i % 4 === 0 ? 'Accepted' : 'WrongAnswer',
            }),
      })),
    };
    let asked: string | null = null;
    await open(page, [
      studio('GET /show', () => show('team', { team })),
      ['GET', at(`${FEED}/board`), () => board(true)],
      [
        'GET',
        at(`${FEED}/runs`),
        (url) => {
          if (!url.searchParams.has('user_id')) return latest;
          asked = url.searchParams.get('user_id');
          return history;
        },
      ],
    ]);
    const marks = page.locator('.bc-screen .tc .timeline .mark');
    await expect(marks).toHaveCount(30);
    expect(asked).toBe(String(team));
    await expect(marks.and(page.locator('.wait'))).toHaveCount(5);
    await expect(marks.and(page.locator('.ok'))).toHaveCount(6);
    await expect(
      page.locator('.bc-screen .tc .timeline .freeze'),
    ).toBeVisible();
  });

  test('a team card draws no timeline before the team has a run', async ({
    page,
  }) => {
    const team = board(false).rows[5]!.user_id;
    await open(page, [
      studio('GET /show', () => show('team', { team })),
      [
        'GET',
        at(`${FEED}/runs`),
        (url) =>
          url.searchParams.has('user_id')
            ? { held_back: false, runs: [] }
            : runs(false),
      ],
    ]);
    const card = page.locator('.bc-screen .tc');
    await expect(card.locator('.problems')).toBeVisible();
    await expect(card.getByTestId('timeline')).toHaveCount(0);
    await expect(card.locator('.runs .item')).toHaveCount(0);
    await expect(card.locator('.reveal:has(.runs)')).not.toHaveClass(/open/);
  });

  test('a team focus plays the team’s screen big and its webcam on the card, asked again until the relay answers', async ({
    page,
  }) => {
    const team = board(false).rows[3]!;
    // The relay refuses the first offer of each feed, then plays.
    const offers = await serveRelay(page, 2);
    const { leaked, unanswered } = await open(page, [
      studio('GET /show', () => show('team', { team: team.user_id })),
      studio('GET /feeds', () =>
        feeds({ relay_url: RELAY, tokens_enforced: true }),
      ),
    ]);
    const screen = page.locator('.bc-screen');
    const playing = screen.locator('.feed');
    await expect(playing).toHaveCount(2);
    // Until a feed plays, the team's photo stands in, and nothing on air
    // says a feed is down.
    await expect(playing.first().locator('.fallback img')).toBeVisible();
    await expect(playing.first().locator('.fallback')).toHaveText('');
    await expect(screen.locator('.focusbar .name')).toHaveText(
      team.display_name,
    );
    await expect(screen.locator('.feed[data-state="playing"]')).toHaveCount(2);
    await expect(screen.locator('.feed .fallback')).toHaveCount(0);
    const paths = offers.map((offer) => offer.path);
    expect(paths).toContain(`/c1/u${team.user_id}/screen/whep`);
    expect(paths).toContain(`/c1/u${team.user_id}/cam/whep`);
    expect(offers.length).toBeGreaterThanOrEqual(4);
    // The machines send no small copies here, so none is asked for.
    expect(paths.filter((path) => path.includes('-thumb/'))).toEqual([]);
    // Each offer shows the relay the feed token, as a bearer token, and
    // never the key or the token in the address.
    expect(offers.every((offer) => !offer.keyed)).toBe(true);
    expect(
      offers.every((offer) => offer.bearer === `Bearer ${FEED_TOKEN}`),
    ).toBe(true);
    expect(offers.every((offer) => !offer.path.includes(FEED_TOKEN))).toBe(
      true,
    );
    expect(leaked).toEqual([]);
    expect(unanswered).toEqual([]);
  });

  test('a cut to a cold team shows its small copy scaled up, never black, and the full feed fades in over it once it warms', async ({
    page,
  }) => {
    const team = board(false).rows[3]!;
    // The team's full screen is cold: the relay has no full feed for it
    // until its machine warms, while its small copy is up all along.
    let warm = false;
    const offers = await serveRelay(
      page,
      (path) => path.endsWith('/screen/whep') && !warm,
    );
    await open(page, [
      studio('GET /show', () => show('team', { team: team.user_id })),
      studio('GET /feeds', () =>
        feeds({
          relay_url: RELAY,
          tokens_enforced: true,
          small_copies: true,
        }),
      ),
    ]);
    const screen = page.locator('.bc-screen');
    const focus = screen.locator('.feed').first();
    await expect(focus).toHaveAttribute('data-state', 'small');
    await expect(focus.locator('.fallback')).toHaveCount(0);
    await expect(focus.locator('video.small')).toBeVisible();
    // The full feed is asked for again every 250 ms while it is cold.
    const fullAsks = () =>
      offers.filter((offer) =>
        offer.path.endsWith(`/u${team.user_id}/screen/whep`),
      ).length;
    await expect.poll(fullAsks).toBeGreaterThanOrEqual(3);
    warm = true;
    await expect(focus).toHaveAttribute('data-state', 'playing');
    // The full feed fades in over the small copy, which stops once it has.
    await expect(focus.locator('video.full')).toHaveCSS('opacity', '1');
    const smallAsks = offers.filter((offer) =>
      offer.path.endsWith(`/u${team.user_id}/screen-thumb/whep`),
    ).length;
    expect(smallAsks).toBeGreaterThanOrEqual(1);
    await expect
      .poll(() =>
        focus
          .locator('video.small')
          .evaluate((v: HTMLVideoElement) => v.srcObject === null),
      )
      .toBe(true);
  });

  test('the team likely to be next plays early and hidden, and the cut to it starts on that picture, moving, with no fade', async ({
    page,
  }) => {
    const team = board(false).rows[3]!;
    let shot: Show = {
      ...show('board'),
      next: nextTeam(team.user_id),
    };
    const offers = await serveRelay(page, () => false);
    await open(page, [
      studio('GET /show', () => shot),
      studio('GET /feeds', () =>
        feeds({ relay_url: RELAY, tokens_enforced: true, small_copies: true }),
      ),
    ]);
    const early = page.locator('video.bc-early');
    await expect(early).toHaveCount(2);
    const drew = () =>
      early.evaluateAll((all) =>
        all.every((v) => (v as HTMLVideoElement).videoWidth > 0),
      );
    await expect.poll(drew).toBe(true);
    for (const video of await early.all()) {
      await expect(video).toHaveCSS('opacity', '0');
      expect(await video.evaluate((v: HTMLVideoElement) => v.muted)).toBe(true);
    }
    const asked = () =>
      offers.map(({ path }) => path.split(`/u${team.user_id}/`)[1]).sort();
    expect(asked()).toEqual(['cam/whep', 'screen/whep']);
    // Every state each slot is in from here on, from its first.
    await page.evaluate(() => {
      const seen: string[] = [];
      const host = window as unknown as {
        __seen: string[];
        __early: Element[];
      };
      host.__seen = seen;
      host.__early = Array.from(document.querySelectorAll('video.bc-early'));
      new MutationObserver(() => {
        for (const slot of Array.from(
          document.querySelectorAll('.bc-screen .feed'),
        )) {
          const full = slot.querySelector('video.full');
          seen.push(
            `${slot.getAttribute('data-state')} ${full && getComputedStyle(full).opacity} ${slot.querySelector('.fallback') !== null}`,
          );
        }
      }).observe(document.body, {
        subtree: true,
        childList: true,
        attributes: true,
      });
    });
    shot = { ...show('team', { team: team.user_id }, 2), next: null };
    const slots = page.locator('.bc-screen .feed');
    await expect(slots).toHaveCount(2);
    await expect(early).toHaveCount(0);
    // The videos on air are the ones that played early, still playing.
    expect(
      await slots.locator('video.full').evaluateAll((on) => {
        const { __early } = window as unknown as { __early: Element[] };
        return on.every(
          (v) => __early.includes(v) && !(v as HTMLVideoElement).paused,
        );
      }),
    ).toBe(true);
    const time = () =>
      slots
        .locator('video.full')
        .first()
        .evaluate((v: HTMLVideoElement) => v.currentTime);
    const then = await time();
    await expect.poll(time).toBeGreaterThan(then);
    // From its first frame each slot plays in full, over no photo.
    const seen = await page.evaluate(
      () => (window as unknown as { __seen: string[] }).__seen,
    );
    expect(new Set(seen)).toEqual(new Set(['playing 1 false']));
    // Nothing more was asked of the relay: no second connection and no
    // small copy.
    expect(asked()).toEqual(['cam/whep', 'screen/whep']);
  });

  test('each view of a split and of a team plays early just the feeds its cut plays', async ({
    page,
  }) => {
    const rows = board(false).rows;
    const teams = [rows[3]!.user_id, rows[5]!.user_id];
    const team = teams[0]!;
    let shot: Show = { ...show('board'), next: null };
    let version = 1;
    const offers = await serveRelay(page, () => false);
    await open(page, [
      studio('GET /show', () => shot),
      studio('GET /feeds', () =>
        feeds({ relay_url: RELAY, tokens_enforced: true }),
      ),
    ]);
    const early = page.locator('video.bc-early');
    const slots = page.locator('.bc-screen .feed');
    for (const { scene, params, feeds } of [
      { scene: 'team', params: { team, view: 'cam' }, feeds: 1 },
      { scene: 'split', params: { teams }, feeds: 2 },
      { scene: 'split', params: { teams, view: 'cam' }, feeds: 2 },
      { scene: 'split', params: { teams, view: 'both' }, feeds: 4 },
    ] as const) {
      const view = 'view' in params ? params.view : undefined;
      const next: NextFeeds = {
        scene,
        teams: scene === 'team' ? [team] : teams,
        view,
      };
      const before = offers.length;
      shot = { ...show('board', {}, ++version), next };
      await expect(early).toHaveCount(feeds);
      await expect
        .poll(() =>
          early.evaluateAll((all) =>
            all.every((v) => (v as HTMLVideoElement).videoWidth > 0),
          ),
        )
        .toBe(true);
      // The scene before has left the frame, its feeds with it.
      await expect(slots).toHaveCount(0);
      shot = { ...show(scene, params, ++version), next: null };
      await expect(page.locator('.bc-screen .feed video.full')).toHaveCount(
        feeds,
      );
      for (const slot of await slots
        .filter({ has: page.locator('video') })
        .all())
        await expect(slot).toHaveAttribute('data-state', 'playing');
      await expect(early).toHaveCount(0);
      expect(offers.length - before, JSON.stringify(next)).toBe(feeds);
    }
  });

  test('an early feed that fails leaves the cut to start as it does without one', async ({
    page,
  }) => {
    const team = board(false).rows[3]!;
    let shot: Show = {
      ...show('board'),
      next: nextTeam(team.user_id),
    };
    let refusing = true;
    const offers = await serveRelay(page, () => refusing);
    await open(page, [
      studio('GET /show', () => shot),
      studio('GET /feeds', () =>
        feeds({ relay_url: RELAY, tokens_enforced: true }),
      ),
    ]);
    await expect.poll(() => offers.length).toBeGreaterThanOrEqual(4);
    refusing = false;
    shot = { ...show('team', { team: team.user_id }, 2), next: null };
    const focus = page.locator('.bc-screen .feed').first();
    await expect(focus).toHaveAttribute('data-state', 'playing');
    await expect(focus.locator('video.full')).toHaveCSS('opacity', '1');
    await expect(page.locator('video.bc-early')).toHaveCount(0);
  });

  test('a feed plays when the only address its offer carries is one the relay cannot reach', async ({
    page,
  }) => {
    // Each offer reaches the relay with one address, in a network nobody
    // is on: the relay learns the overlay's own from the overlay's checks.
    const team = board(false).rows[3]!;
    const carried: string[][] = [];
    const offers = await serveRelay(
      page,
      () => false,
      (offer) => {
        const lines = offer
          .split('\r\n')
          .filter((line) => !/^a=(candidate|end-of-candidates)/.test(line));
        const mid = lines.findIndex((line) => line.startsWith('a=mid:'));
        lines.splice(
          mid + 1,
          0,
          'a=candidate:1 1 udp 2113937151 203.0.113.9 50000 typ host',
        );
        carried.push(lines.filter((line) => line.startsWith('a=candidate:')));
        return lines.join('\r\n');
      },
    );
    await open(page, [
      studio('GET /show', () => show('team', { team: team.user_id })),
      studio('GET /feeds', () =>
        feeds({ relay_url: RELAY, tokens_enforced: true }),
      ),
    ]);
    const slots = page.locator('.bc-screen .feed');
    await expect(slots).toHaveCount(2);
    for (const slot of await slots.all()) {
      await expect(slot).toHaveAttribute('data-state', 'playing');
    }
    // At its first ask, with that address alone.
    expect(offers).toHaveLength(2);
    for (const addresses of carried) {
      expect(addresses).toHaveLength(1);
      expect(addresses[0]).toContain('203.0.113.9');
    }
  });

  test('a cut to a team other than the one played early shows that team, never the early one', async ({
    page,
  }) => {
    const rows = board(false).rows;
    const [a, b, c] = [rows[3]!.user_id, rows[5]!.user_id, rows[7]!.user_id];
    let shot: Show = { ...show('board'), next: nextTeam(a) };
    const offers = await serveRelay(page, () => false);
    await open(page, [
      studio('GET /show', () => shot),
      studio('GET /feeds', () =>
        feeds({ relay_url: RELAY, tokens_enforced: true }),
      ),
    ]);
    const early = page.locator('video.bc-early');
    const slots = page.locator('.bc-screen .feed video.full');
    const drew = () =>
      early.evaluateAll(
        (all) =>
          all.length === 2 &&
          all.every((v) => (v as HTMLVideoElement).videoWidth > 0),
      );
    // Notes the videos played early so far, by the team they are of.
    const note = (team: number) =>
      early.evaluateAll((all, team) => {
        const host = window as unknown as { __of?: Map<Element, number> };
        host.__of ??= new Map();
        for (const video of all) host.__of.set(video, team);
      }, team);
    const onAir = () =>
      slots.evaluateAll((all) => {
        const { __of } = window as unknown as { __of: Map<Element, number> };
        return all.map((video) => __of.get(video) ?? null);
      });
    const asks = (team: number) =>
      offers.filter(({ path }) => path.includes(`/u${team}/`)).length;

    // Team a plays early; the cut is to b.
    await expect.poll(drew).toBe(true);
    await note(a);
    shot = { ...show('team', { team: b }, 2), next: null };
    await expect(slots).toHaveCount(2);
    expect(await onAir()).toEqual([null, null]);
    await expect.poll(() => asks(b)).toBe(2);
    await expect(early).toHaveCount(0);

    // Preview changes from a to c and c is cut to in one move, before the
    // overlay heard c was next: c is asked for afresh.
    shot = { ...show('board', {}, 3), next: nextTeam(a) };
    await expect.poll(drew).toBe(true);
    await note(a);
    shot = { ...show('team', { team: c }, 4), next: null };
    await expect.poll(() => asks(c)).toBe(2);
    await expect(early).toHaveCount(0);
    expect(await onAir()).not.toContain(a);
  });

  test('a team no longer next is closed, and no screen plays early once results are held', async ({
    page,
  }) => {
    const rows = board(false).rows;
    const [a, b] = [rows[3]!.user_id, rows[5]!.user_id];
    let next: NextFeeds | null = nextTeam(a);
    let held = false;
    const offers = await serveRelay(page, () => false);
    await open(page, [
      studio('GET /show', () => ({ ...show('board'), next })),
      studio('GET /feeds', () =>
        feeds({ relay_url: RELAY, tokens_enforced: true }),
      ),
      ['GET', at(`${FEED}/board`), () => board(held)],
    ]);
    const early = page.locator('video.bc-early');
    const asked = (team: number) =>
      offers
        .filter(({ path }) => path.includes(`/u${team}/`))
        .map(({ path }) => path.split('/').at(-2));
    await expect.poll(() => asked(a).sort()).toEqual(['cam', 'screen']);
    await expect(early).toHaveCount(2);
    // Results are held: the screen goes at once, the webcam stays.
    held = true;
    await expect(early).toHaveCount(1);
    next = nextTeam(b);
    await expect.poll(() => asked(b)).toEqual(['cam']);
    await expect(early).toHaveCount(1);
    next = null;
    await expect(early).toHaveCount(0);
    expect(asked(b)).toEqual(['cam']);
  });

  test('a full feed that drops on air holds its last picture, which fades over the small copy or the photo, never a cut', async ({
    page,
  }) => {
    const team = board(false).rows[3]!;
    const full = `/u${team.user_id}/screen/whep`;
    let down = false;
    const offers = await serveRelay(
      page,
      (path) => path.endsWith(full) && down,
    );
    await open(page, [
      studio('GET /show', () => show('team', { team: team.user_id })),
      studio('GET /feeds', () =>
        feeds({
          relay_url: RELAY,
          tokens_enforced: true,
          small_copies: true,
        }),
      ),
    ]);
    const focus = page.locator('.bc-screen .feed').first();
    await expect(focus).toHaveAttribute('data-state', 'playing');
    await expect(focus.locator('video.full')).toHaveCSS('opacity', '1');
    await expect(focus.locator('.fallback')).toHaveCount(0);
    // What the slot shows from here on, as each change lands.
    await focus.evaluate((slot) => {
      const seen: string[] = [];
      (window as unknown as { __seen: string[] }).__seen = seen;
      const note = () => {
        const still = slot.querySelector('canvas.still');
        const small = slot.querySelector('video.small');
        seen.push(
          [
            slot.getAttribute('data-state'),
            still?.classList.contains('held') ? 'held' : '-',
            small?.classList.contains('in') ? 'small' : '-',
          ].join(' '),
        );
      };
      new MutationObserver(note).observe(slot, {
        subtree: true,
        attributes: true,
        attributeFilter: ['class', 'data-state'],
      });
    });
    // The relay loses the full feed: its frames stop and it is refused.
    down = true;
    const sessions = offers.flatMap((offer, i) =>
      offer.path.endsWith(full) ? [`/session/${i + 1}`] : [],
    );
    await page.evaluate((ids) => {
      const relay = (
        window as unknown as {
          __fakeRelay: { peers: Map<string, RTCPeerConnection> };
        }
      ).__fakeRelay;
      for (const id of ids) relay.peers.get(id)?.close();
    }, sessions);
    // Its last picture holds over the slot for the small copy, up to a
    // second, then fades over whatever is under it: the slot never cuts.
    await expect(focus).toHaveAttribute('data-state', 'small', {
      timeout: 15_000,
    });
    const still = focus.locator('canvas.still');
    await expect(still).not.toHaveClass(/held/);
    await expect(still).toHaveCSS('opacity', '0');
    await expect(focus.locator('video.small')).toHaveCSS('opacity', '1');
    const seen = await page.evaluate(
      () => (window as unknown as { __seen: string[] }).__seen,
    );
    const held = seen.findIndex((s) => s.includes('held'));
    const smallIn = seen.findIndex((s) => s.endsWith('small'));
    expect(held, seen.join(', ')).toBeGreaterThanOrEqual(0);
    // Held from the frame the feed left, before it said it was down, and
    // the small copy fading in after.
    expect(seen[held], seen.join(', ')).toMatch(/^playing held/);
    expect(smallIn, seen.join(', ')).toBeGreaterThan(held);
    expect(
      offers.some((offer) =>
        offer.path.endsWith(`/u${team.user_id}/screen-thumb/whep`),
      ),
    ).toBe(true);
  });

  test('while results are held, the focus and every split slot play webcams, never a screen', async ({
    page,
  }) => {
    const rows = board(true).rows;
    let shot = show('team', { team: rows[0]!.user_id });
    const offers = await serveRelay(page);
    await open(page, [
      studio('GET /show', () => shot),
      studio('GET /feeds', () =>
        feeds({ relay_url: RELAY, tokens_enforced: true }),
      ),
      ['GET', at(`${FEED}/board`), () => board(true)],
    ]);
    const screen = page.locator('.bc-screen');
    await expect(screen.locator('.focusbar .frozen')).toBeVisible();
    await expect.poll(() => offers.length).toBeGreaterThan(0);
    shot = show('split', {
      teams: rows.slice(4, 8).map((row) => row.user_id),
    });
    await page.reload();
    await expect(screen.locator('.split .feed')).toHaveCount(4);
    await expect(screen.locator('.split .plate .frozen')).toHaveCount(4);
    await expect
      .poll(() => new Set(offers.map((offer) => offer.path)).size)
      .toBe(5);
    expect(offers.every((offer) => offer.path.endsWith('/cam/whep'))).toBe(
      true,
    );
  });

  test('with staff letting screens on air while results are hidden, the focus plays the screen', async ({
    page,
  }) => {
    const rows = board(true).rows;
    const offers = await serveRelay(page);
    await open(page, [
      studio('GET /show', () => show('team', { team: rows[0]!.user_id })),
      studio('GET /feeds', () =>
        feeds({
          relay_url: RELAY,
          tokens_enforced: true,
          screens_while_held: true,
        }),
      ),
      ['GET', at(`${FEED}/board`), () => board(true)],
    ]);
    await expect
      .poll(() => offers.some((offer) => offer.path.endsWith('/screen/whep')))
      .toBe(true);
  });

  test('a contest that hides results its board never says are held plays webcams, until they are public', async ({
    page,
  }) => {
    const rows = board(false, { scored: true }).rows;
    let results: 'held' | 'open' = 'held';
    const offers = await serveRelay(page);
    const screens = () =>
      offers.filter((offer) => offer.path.endsWith('/screen/whep')).length;
    await open(page, [
      studio('GET /show', () => show('team', { team: rows[0]!.user_id })),
      studio('GET /feeds', () =>
        feeds({
          relay_url: RELAY,
          tokens_enforced: true,
          results,
          hold: 'until_end',
        }),
      ),
      ['GET', at(`${FEED}/board`), () => board(false, { scored: true })],
    ]);
    await expect.poll(() => offers.length).toBeGreaterThan(0);
    await page.clock.runFor(5_000);
    expect(screens()).toBe(0);
    results = 'open';
    await page.clock.runFor(5_000);
    await expect.poll(screens).toBeGreaterThan(0);
    // Held again: the screen on air gives way to the webcam.
    await expect(page.locator('.focusbar')).toBeVisible();
    const webcams = offers.length - screens();
    results = 'held';
    await page.clock.runFor(5_000);
    await expect.poll(() => offers.length - screens()).toBeGreaterThan(webcams);
  });

  test('a team at work on its screen is marked 20 s after it starts and until 20 s after it stops', async ({
    page,
  }) => {
    const rows = board(false).rows;
    const team = rows[3]!.user_id;
    let working = [team, rows[5]!.user_id];
    let shot = show('team', { team });
    await serveRelay(page);
    const { unanswered } = await open(page, [
      studio('GET /show', () => shot),
      studio('GET /feeds', () =>
        feeds({ relay_url: RELAY, tokens_enforced: true }),
      ),
      studio('GET /activity', () => ({ working })),
    ]);
    const mark = page.locator('.bc-screen [data-testid="working-mark"]');
    await expect(page.locator('.bc-screen .tc .name')).toBeVisible();
    // Listed, but not yet for 20 s: no mark.
    await page.clock.runFor(15_000);
    await expect(mark).toHaveCount(0);
    await page.clock.runFor(6_000);
    await expect(mark).toHaveText('Working');
    // Off the list: the mark stays 20 s more, then goes.
    working = [];
    await page.clock.runFor(12_000);
    await expect(mark).toHaveText('Working');
    await page.clock.runFor(20_000);
    await expect(mark).toHaveCount(0);
    // A split marks each team at work on its own plate.
    working = [rows[0]!.user_id, rows[2]!.user_id];
    shot = show('split', { teams: rows.slice(0, 4).map((r) => r.user_id) });
    await page.reload();
    await expect(page.locator('.bc-screen .split .plate')).toHaveCount(4);
    await page.clock.runFor(31_000);
    const plates = page.locator('.bc-screen .split .slot');
    await expect(plates.locator('[data-testid="working-mark"]')).toHaveCount(2);
    for (const id of working) {
      await expect(
        page.locator(
          `.bc-screen .split .slot[data-team="${id}"] [data-testid="working-mark"]`,
        ),
      ).toBeVisible();
    }
    expect(unanswered).toEqual([]);
  });

  test('no team is marked at work while screens are held, or with no list', async ({
    page,
  }) => {
    const rows = board(true).rows;
    const team = rows[0]!.user_id;
    let reads = 0;
    let held = true;
    await serveRelay(page);
    await open(page, [
      studio('GET /show', () => show('team', { team })),
      studio('GET /feeds', () =>
        feeds({ relay_url: RELAY, tokens_enforced: true }),
      ),
      ['GET', at(`${FEED}/board`), () => board(held)],
      studio('GET /activity', () => {
        reads += 1;
        return { working: [team] };
      }),
    ]);
    const mark = page.locator('.bc-screen [data-testid="working-mark"]');
    await expect(page.locator('.bc-screen .tc .frozen')).toBeVisible();
    await page.clock.runFor(60_000);
    expect(reads).toBeGreaterThan(2);
    await expect(mark).toHaveCount(0);
    // Results open: the mark comes, as screens may go on air again.
    held = false;
    await page.clock.runFor(5_000);
    await expect(page.locator('.bc-screen .tc .frozen')).toHaveCount(0);
    await expect(mark).toBeVisible();
  });

  test('a split can carry each team’s webcam in the corner of its screen, and drops it while results are held', async ({
    page,
  }) => {
    const rows = board(false).rows;
    const teams = rows.slice(0, 4).map((row) => row.user_id);
    let held = false;
    const offers = await serveRelay(page, 0);
    await open(page, [
      studio('GET /show', () => show('split', { teams, view: 'both' })),
      studio('GET /feeds', () =>
        feeds({ relay_url: RELAY, tokens_enforced: true }),
      ),
      ['GET', at(`${FEED}/board`), () => board(held)],
    ]);
    const screen = page.locator('.bc-screen');
    await expect(
      screen.locator('.split .feed.inset[data-state="playing"]'),
    ).toHaveCount(4);
    const paths = new Set(offers.map((offer) => offer.path));
    for (const team of teams) {
      expect(paths).toContain(`/c1/u${team}/screen/whep`);
      expect(paths).toContain(`/c1/u${team}/cam/whep`);
    }
    // Each webcam lies inside its team's screen.
    const slot = screen.locator('.split .slot').first();
    const big = (await slot.locator('.feed:not(.inset)').boundingBox())!;
    const cam = (await slot.locator('.feed.inset').boundingBox())!;
    expect(cam.x).toBeGreaterThan(big.x);
    expect(cam.y + cam.height).toBeLessThan(big.y + big.height);
    held = true;
    offers.length = 0;
    await page.reload();
    await expect(screen.locator('.split .plate .frozen')).toHaveCount(4);
    await expect(screen.locator('.split .feed.inset')).toHaveCount(0);
    await expect.poll(() => offers.length).toBeGreaterThan(0);
    expect(offers.every((offer) => offer.path.endsWith('/cam/whep'))).toBe(
      true,
    );
  });

  /** Checks every split panel: nothing see-through, and each team's
      plate inside its panel with its name and school on one line each, at
      28px or larger. */
  async function checkSplit(page: Page, size: 4 | 8, empty: number[]) {
    const split = page.locator(`.bc-screen .split.n${size}`);
    // One backing covers the area above the bar.
    const back = split.locator('.backing');
    await expect(back).toHaveCSS('left', '64px');
    await expect(back).toHaveCSS('top', '48px');
    await expect(back).toHaveCSS('width', '1792px');
    await expect(back).toHaveCSS('height', '904px');
    const backing = (await back.boundingBox())!;
    const bar = (await page.locator('.bc-screen .bar').boundingBox())!;
    expect(backing.y + backing.height).toBeLessThanOrEqual(bar.y + 0.5);
    const plates = split.locator('.plate');
    await expect(plates).toHaveCount(size - empty.length);
    for (let i = 0; i < size - empty.length; i += 1) {
      const plate = plates.nth(i);
      const box = (await plate.boundingBox())!;
      expect(box.x).toBeGreaterThanOrEqual(backing.x);
      expect(box.y + box.height).toBeLessThanOrEqual(
        backing.y + backing.height,
      );
      for (const part of ['.name', '.school', '.count', '.rank']) {
        const el = plate.locator(part);
        const at = (await el.boundingBox())!;
        expect(at.x).toBeGreaterThanOrEqual(box.x - 0.5);
        expect(at.x + at.width).toBeLessThanOrEqual(box.x + box.width + 0.5);
        expect(at.y + at.height).toBeLessThanOrEqual(box.y + box.height + 0.5);
        const size = await el.evaluate((node) =>
          parseFloat(getComputedStyle(node).fontSize),
        );
        expect(size, part).toBeGreaterThanOrEqual(28);
      }
      // A name too long for its plate ends in an ellipsis on one line.
      const name = (await plate.locator('.name').boundingBox())!;
      expect(name.height).toBeLessThanOrEqual(56);
    }
    for (const i of empty) {
      await expect(split.locator('.feed').nth(i)).toHaveAttribute(
        'data-state',
        'empty',
      );
    }
  }

  test('a split of eight fills the frame above the bar, keeps long names inside their plates and leaves a team off the board empty', async ({
    page,
  }) => {
    const rows = board(false, { extreme: true }).rows;
    const teams = [0, 1, 2, 3, 6, 9, 12].map((i) => rows[i]!.user_id);
    teams.splice(4, 0, 99_999);
    await serveRelay(page);
    await open(page, [
      studio('GET /show', () => show('split', { teams })),
      studio('GET /feeds', () =>
        feeds({ relay_url: RELAY, tokens_enforced: true }),
      ),
      ['GET', at(`${FEED}/board`), () => board(false, { extreme: true })],
    ]);
    const split = page.locator('.bc-screen .split.n8');
    await expect(split.locator('.feed')).toHaveCount(8);
    await expect(split.locator('.feed').nth(4)).toHaveText('');
    await checkSplit(page, 8, [4]);
    // 26 problems are too many for lettered tiles in a panel of eight: the
    // tiles are colour alone, never type under 28px.
    const tiles = split.locator('.plate').first().locator('.tiles');
    await expect(tiles).toHaveClass(/dense/);
    await expect(tiles.locator('.cell')).toHaveCount(26);
    await expect(tiles).toHaveText('');
  });

  test('a split of four carries each team’s rank, logo and a lettered tile per problem', async ({
    page,
  }) => {
    const rows = board(false).rows;
    const offers = await serveRelay(page);
    const { unanswered } = await open(page, [
      studio('GET /show', () =>
        show('split', { teams: rows.slice(0, 4).map((r) => r.user_id) }),
      ),
    ]);
    const split = page.locator('.bc-screen .split.n4');
    const slots = split.locator('.feed');
    await expect(slots).toHaveCount(4);
    await expect(slots.first()).toHaveAttribute('data-state', 'none');
    await expect(slots.first().locator('.fallback img')).toBeVisible();
    const plate = split.locator('.plate').first();
    await expect(plate.locator('.name')).toHaveText(rows[0]!.display_name);
    await expect(plate.locator('.rank')).toHaveText('1');
    await expect(plate.locator('.logo img')).toHaveAttribute('src', /^blob:/);
    const tiles = plate.locator('.tiles .cell');
    await expect(tiles).toHaveCount(13);
    await expect(tiles.first()).toHaveText('A');
    // A solved problem's tile is filled as on the board.
    const solved = rows[0]!.cells.findIndex((c) => c.status === 'solved');
    await expect(tiles.nth(solved)).toHaveClass(/\b(ok|first)\b/);
    await checkSplit(page, 4, []);
    // Without a relay, no feed is asked for.
    expect(offers).toEqual([]);
    expect(unanswered).toEqual([]);
  });

  test('a board read that goes stale takes every split slot to webcams', async ({
    page,
  }) => {
    const rows = board(false).rows;
    let down = false;
    const offers = await serveRelay(page);
    await open(page, [
      studio('GET /show', () =>
        show('split', { teams: rows.slice(0, 4).map((r) => r.user_id) }),
      ),
      studio('GET /feeds', () =>
        feeds({ relay_url: RELAY, tokens_enforced: true }),
      ),
      [
        'GET',
        at(`${FEED}/board`),
        () =>
          down
            ? new ErrorReply(503, { code: 'DATABASE_UNAVAILABLE', message: '' })
            : board(false),
      ],
    ]);
    await expect
      .poll(() => offers.filter((o) => o.path.endsWith('/screen/whep')).length)
      .toBeGreaterThanOrEqual(4);
    // The board stops answering: a screen could now show what the board
    // would hold back, so only webcams are asked for.
    down = true;
    await page.clock.runFor(8_000);
    await expect
      .poll(() => offers.filter((o) => o.path.endsWith('/cam/whep')).length)
      .toBeGreaterThanOrEqual(4);
    await expect(page.locator('.bc-screen .split .feed')).toHaveCount(4);
  });

  test('a relay that takes an offer and never answers is asked again, and a session it answers late is ended', async ({
    page,
  }) => {
    const team = board(false).rows[0]!;
    const asked: string[] = [];
    const ended: string[] = [];
    const late: (() => Promise<void>)[] = [];
    const cors = {
      'Access-Control-Allow-Origin': '*',
      'Access-Control-Allow-Methods': 'POST, DELETE',
      'Access-Control-Allow-Headers': 'Content-Type, Authorization',
      'Access-Control-Expose-Headers': 'Location',
    };
    await page.route(`${RELAY}/**`, (route, request) => {
      const { pathname } = new URL(request.url());
      if (request.method() === 'POST' && pathname.endsWith('/screen/whep')) {
        asked.push(pathname);
        const session = `/session/${asked.length}`;
        late.push(() =>
          route.fulfill({
            status: 201,
            headers: { ...cors, Location: session },
            body: 'v=0',
          }),
        );
        return;
      }
      if (request.method() === 'DELETE') ended.push(pathname);
      return route.fulfill({
        status: request.method() === 'POST' ? 503 : 204,
        headers: cors,
      });
    });
    let scene = show('team', { team: team.user_id });
    await open(page, [
      studio('GET /show', () => scene),
      studio('GET /feeds', () =>
        feeds({ relay_url: RELAY, tokens_enforced: true }),
      ),
    ]);
    await expect.poll(() => asked.length).toBe(1);
    // The page's clock moves only a second at a time from here: the second
    // offer is given up on too, 10 s after it is made, and a clock running
    // on by itself could reach that before the relay answers it.
    await page.clock.pauseAt((await page.evaluate(() => Date.now())) + 1_000);
    const secondsUntil = (check: () => Promise<void>) =>
      expect(async () => {
        await page.clock.runFor(1_000);
        await check();
      }).toPass();
    // Given up on, then asked again.
    await secondsUntil(async () => expect(asked.length).toBe(2));
    // The feed leaves the air before the relay answers: nobody plays that
    // session, so it is ended rather than left on the relay.
    scene = show('board', {}, 2);
    await secondsUntil(() =>
      expect(page.locator('.bc-screen .focusbar')).toHaveCount(0, {
        timeout: 1_000,
      }),
    );
    await late[1]!();
    await expect.poll(() => ended).toEqual(['/session/2']);
  });

  test('a hidden page asks the relay for nothing until it shows again', async ({
    page,
  }) => {
    const team = board(false).rows[0]!;
    const offers = await serveRelay(page);
    await page.addInitScript(() => {
      let hidden = false;
      Object.defineProperty(document, 'hidden', { get: () => hidden });
      Object.defineProperty(document, 'visibilityState', {
        get: () => (hidden ? 'hidden' : 'visible'),
      });
      (window as unknown as { setHidden: (h: boolean) => void }).setHidden = (
        h,
      ) => {
        hidden = h;
        document.dispatchEvent(new Event('visibilitychange'));
      };
    });
    await open(page, [
      studio('GET /show', () => show('team', { team: team.user_id })),
      studio('GET /feeds', () =>
        feeds({ relay_url: RELAY, tokens_enforced: true }),
      ),
    ]);
    await expect.poll(() => offers.length).toBeGreaterThanOrEqual(2);
    await page.evaluate(() =>
      (window as unknown as { setHidden: (h: boolean) => void }).setHidden(
        true,
      ),
    );
    const asked = offers.length;
    await page.clock.runFor(60_000);
    expect(offers.length).toBe(asked);
    await page.evaluate(() =>
      (window as unknown as { setHidden: (h: boolean) => void }).setHidden(
        false,
      ),
    );
    await expect.poll(() => offers.length).toBeGreaterThan(asked);
  });

  test('a team card keeps its place without a picture that fails to load', async ({
    page,
  }) => {
    const team = board(false).rows[0]!;
    await open(
      page,
      [studio('GET /show', () => show('team', { team: team.user_id }))],
      PAGE,
      new Set([photoHash(0)!]),
    );
    const card = page.locator('.bc-screen .tc');
    await expect(card.locator('img.logo')).toBeVisible();
    await expect(card.locator('img.photo')).toHaveCount(0);
    await expect(card.locator('.name')).toHaveText(team.display_name);
  });

  test('team pictures that keep failing are asked for less often, and Operations hears how many', async ({
    page,
  }) => {
    const photos = new Set(Array.from({ length: 12 }, (_, i) => photoHash(i)!));
    const { pictures } = await open(
      page,
      [studio('GET /show', () => show('board'))],
      PAGE,
      photos,
    );
    await expect(page.locator('.bc-screen .board')).toBeVisible();
    const reports: Record<string, unknown>[] = [];
    page.on('request', (request) => {
      if (request.url().endsWith('/broadcast/issues'))
        reports.push(request.postDataJSON());
    });
    // A minute of board reads every 2 s, each naming every picture.
    for (let i = 0; i < 20; i += 1) await page.clock.runFor(3_000);
    const asked = (hash: string) =>
      pictures.filter((read) => read.hash === hash).length;
    // Waiting 4, 8, 16 and 32 s: five tries a minute, not thirty.
    expect(asked(photoHash(0)!)).toBeGreaterThan(1);
    expect(asked(photoHash(0)!)).toBeLessThanOrEqual(6);
    // A logo that loads is asked for once.
    expect(asked(logoHash(0))).toBe(1);
    await expect
      .poll(() => reports.filter((r) => r.condition === 'pictures').length)
      .toBe(1);
    expect(reports.find((r) => r.condition === 'pictures')!.summary).toBe(
      '12 team pictures fail: 503 ×12',
    );
  });

  test('a team the public board does not list keeps the board up', async ({
    page,
  }) => {
    await open(page, [studio('GET /show', () => show('team', { team: 99 }))]);
    await expect(
      page.locator('.bc-screen .board .row:not([aria-hidden])'),
    ).toHaveCount(13);
    await expect(page.locator('.bc-screen .tc')).toHaveCount(0);
  });

  test('problem stats count solves and tries per problem from the board', async ({
    page,
  }) => {
    const frozen = board(true);
    await open(page, [
      studio('GET /show', () => show('stats', { problem: 'C' })),
      ['GET', at(`${FEED}/board`), () => frozen],
    ]);
    const stats = page.locator('.bc-screen .stats');
    await expect(stats.locator('.row')).toHaveCount(13);
    const solvedA = frozen.rows.filter(
      (row) => row.cells[0]!.status === 'solved',
    ).length;
    const triedA = frozen.rows.filter(
      (row) => row.cells[0]!.status !== 'untried',
    ).length;
    const a = stats.locator('.row').first();
    await expect(a.locator('.num').first()).toHaveText(String(solvedA));
    await expect(a.locator('.num.dim')).toHaveText(String(triedA));
    const firstA = frozen.rows.find((row) => row.cells[0]!.first_solve)!;
    await expect(a.locator('.first .who')).toHaveText(firstA.display_name);
    await expect(stats.locator('.row.featured .lbl')).toHaveText('C');
    await expect(stats.locator('.head .frozen')).toBeVisible();
  });

  test('a problem nobody solved reads as not solved yet, and once the contest is over, as never solved', async ({
    page,
  }) => {
    const served = board(false);
    // Nobody solves K, the eleventh problem.
    for (const row of served.rows) {
      row.cells[10] = { status: 'rejected', rejected: 2 } as never;
    }
    await open(
      page,
      [
        studio('GET /show', () => show('stats', {})),
        ['GET', at(`${FEED}/board`), () => served],
      ],
      PAGE,
      new Set(),
      {},
      // The contest clock follows the page's.
      true,
    );
    const k = page.locator('.bc-screen .stats .row').nth(10);
    await expect(k.locator('.face.in .none')).toHaveText('Not solved yet');
    // Five hours after the start, which was an hour before NOW.
    await page.clock.setFixedTime(NOW + 4 * 60 * 60_000 + 60_000);
    await page.clock.runFor(1_500);
    await expect(k.locator('.face.in .none')).toHaveText('Nobody solved it');
  });

  test('a problem nobody solved on a board still frozen after the end has a result to come', async ({
    page,
  }) => {
    const served = board(true);
    for (const row of served.rows) row.cells[10] = { status: 'untried' };
    await open(
      page,
      [
        studio('GET /show', () => show('stats', {})),
        ['GET', at(`${FEED}/board`), () => served],
      ],
      PAGE,
      new Set(),
      {},
      true,
    );
    const k = page.locator('.bc-screen .stats .row').nth(10);
    await expect(k.locator('.face.in .none')).toHaveText('Not solved yet');
    await page.clock.setFixedTime(NOW + 4 * 60 * 60_000 + 60_000);
    await page.clock.runFor(1_500);
    await expect(k.locator('.face.in .none')).toHaveText('Result to come');
  });

  test("a contest that hides each problem's result says so on the board and in the stats, and counts nothing", async ({
    page,
  }) => {
    const hidden = board(false, { scored: true });
    const served = {
      ...hidden,
      problem_results_hidden: true,
      problems: hidden.problems.map((p) => ({ ...p, max_score: 100 })),
      rows: hidden.rows.map((row) => ({
        ...row,
        cells: row.cells.map(() => ({ status: 'untried' as const })),
      })),
    };
    let shot = show('board');
    await open(page, [
      studio('GET /show', () => shot),
      ['GET', at(`${FEED}/board`), () => served],
    ]);
    const screen = page.locator('.bc-screen');
    await expect(screen.locator('.board .head')).toContainText(
      'Problem results hidden',
    );
    shot = show('stats', {}, 2);
    await page.clock.runFor(2_000);
    await expect(screen.locator('.stats')).toHaveText('Problem results hidden');
  });

  test('a contest that hides its standings puts that on air, never a board of zeros', async ({
    page,
  }) => {
    let shot = show('board');
    await open(page, [
      studio('GET /show', () => shot),
      [
        'GET',
        at(`${FEED}/board`),
        () => ({ ...board(false), full: false, rows: [] }),
      ],
      [
        'GET',
        at(`${FEED}/runs`),
        () => new ErrorReply(403, { code: 'RUNS_HIDDEN', message: '' }),
      ],
    ]);
    const screen = page.locator('.bc-screen');
    await expect(screen.locator('.board')).toHaveText(
      'Standings hidden for now',
    );
    shot = show('stats', {}, 2);
    await page.clock.runFor(2_000);
    await expect(screen.locator('.stats')).toHaveText(
      'Standings hidden for now',
    );
  });

  test('the latest results on a slate run newest first, each said as the ticker says it, beside the time left', async ({
    page,
  }) => {
    const slate = {
      background: { source: 'theme' },
      blocks: [
        {
          id: 'runs',
          kind: 'live',
          x: 96,
          y: 96,
          w: 900,
          h: 280,
          props: { feed: 'ticker' },
        },
        {
          id: 'left',
          kind: 'live',
          x: 96,
          y: 500,
          w: 900,
          h: 96,
          props: { feed: 'bar' },
        },
      ],
    } as unknown as Slate;
    await open(page, [
      studio('GET /show', () => show('slate', { slate: 7, version: 2 })),
      ['GET', at(`${FEED}/board`), () => board(true)],
      studio(
        'GET /slates/{slate_id}',
        () => ({ id: 7, name: 'live', version: 2, slate }),
        { slate_id: 7 },
      ),
    ]);
    // The newest run is still being judged: it has no result yet.
    const judged = runs(false).runs.filter((run) => run.status === 'judged');
    const lines = page.locator('.bc-slate-live li');
    await expect(lines).toHaveCount(4);
    await expect(lines.locator('.name')).toHaveText(
      judged.slice(0, 4).map((run) => run.display_name!),
    );
    await expect(lines.locator('b')).toHaveText([
      'First solve',
      'Time limit',
      'Accepted',
      'Runtime error',
    ]);
    // A frozen board moves no clock: the block counts the contest's time.
    await expect(page.locator('.bc-slate-bar .lbl')).toHaveText('Left');
  });

  test('a slate draws the version on air, long text fitted inside its blocks, its picture read with the key', async ({
    page,
  }) => {
    const hash = 'a'.repeat(64);
    const asked: { version: string | null }[] = [];
    const text = (id: string, words: string, box: number[], role: string) => ({
      id,
      kind: 'text',
      x: box[0],
      y: box[1],
      w: box[2],
      h: box[3],
      props: {
        text: words,
        role,
        align: 'center',
        weight: 'bold',
        colour: 'paper',
      },
    });
    const { unanswered, leaked, artwork } = await open(page, [
      studio('GET /show', () => show('slate', { slate: 7, version: 2 })),
      studio(
        'GET /slates/{slate_id}',
        (url) => {
          asked.push({ version: url.searchParams.get('version') });
          return {
            id: 7,
            name: 'Opening',
            version: 2,
            slate: {
              theme: 'default',
              background: { source: 'theme', fit: 'cover' },
              blocks: [
                text(
                  'zh',
                  '第五十一届国际大学生程序设计竞赛亚洲区域赛总决赛暨颁奖典礼即将开始，请各位选手和观众耐心等待',
                  [96, 96, 1728, 216],
                  'display',
                ),
                text(
                  'en',
                  'The 51st International Collegiate Programming Contest Asia Regional Finals and Awards Ceremony will begin shortly. '.repeat(
                    4,
                  ),
                  [96, 400, 900, 120],
                  'title',
                ),
                {
                  id: 'logo',
                  kind: 'image',
                  x: 1400,
                  y: 400,
                  w: 400,
                  h: 400,
                  props: { asset: hash, fit: 'contain' },
                },
                {
                  id: 'kit',
                  kind: 'image',
                  x: 96,
                  y: 600,
                  w: 400,
                  h: 200,
                  props: { asset: 'kit:logo', fit: 'contain' },
                },
              ],
            },
          };
        },
        { slate_id: 7 },
      ),
    ]);
    const slate = page.locator('.bc-screen .bc-slate');
    await expect(slate.locator('[data-block="logo"] img')).toBeVisible();
    expect(asked[0]).toEqual({ version: '2' });
    expect(artwork.length).toBeGreaterThan(0);
    expect(artwork.every(Boolean)).toBe(true);
    // A kit slot the contest left empty draws nothing.
    await expect(slate.locator('[data-block="kit"] img')).toHaveCount(0);
    for (const id of ['zh', 'en']) {
      const block = slate.locator(`[data-block="${id}"]`);
      const inner = block.locator('.bc-slate-text');
      const [outer, box] = [
        await block.boundingBox(),
        await inner.boundingBox(),
      ];
      expect(box!.y).toBeGreaterThanOrEqual(outer!.y - 1);
      expect(box!.y + box!.height).toBeLessThanOrEqual(
        outer!.y + outer!.height + 1,
      );
      const size = await inner.evaluate((el) =>
        parseFloat(getComputedStyle(el).fontSize),
      );
      expect(size).toBeGreaterThanOrEqual(28);
    }
    // The Han title shrinks below its role size and keeps every character;
    // the long English one reaches the floor and ends with an ellipsis.
    const zh = slate.locator('[data-block="zh"] .bc-slate-text');
    expect(
      await zh.evaluate((el) => parseFloat(getComputedStyle(el).fontSize)),
    ).toBeLessThan(144);
    await expect(zh).not.toHaveClass(/clamped/);
    await expect(slate.locator('[data-block="en"] .bc-slate-text')).toHaveClass(
      /clamped/,
    );
    // Cut at whole lines, the last ending with an ellipsis, after the faces
    // load as well as before.
    await page.evaluate(() => document.fonts.ready);
    expect(
      await slate
        .locator('[data-block="en"] .bc-slate-text')
        .evaluate((el) => getComputedStyle(el).webkitLineClamp),
    ).toBe('3');
    expect(leaked).toEqual([]);
    expect(unanswered).toEqual([]);
  });

  test('a slate binds to the kit the overlay reads with its key', async ({
    page,
  }) => {
    const hash = 'a'.repeat(64);
    const kitReads: (string | undefined)[] = [];
    page.on('request', (request) => {
      if (new URL(request.url()).pathname.endsWith('/contests/1/kit')) {
        kitReads.push(request.headers()['x-broadcast-key']);
      }
    });
    const { leaked } = await open(
      page,
      [
        studio('GET /show', () => show('slate', { slate: 7, version: 2 })),
        studio('GET /kit', () => ({
          version: 3,
          kit: {
            logo: hash,
            sponsors: [{ asset: hash, luma: 0.1 }],
            tone: 'dark',
          },
        })),
        studio(
          'GET /slates/{slate_id}',
          () => ({
            id: 7,
            name: 'Sponsors',
            version: 2,
            slate: {
              theme: 'default',
              background: { source: 'kit', fit: 'cover' },
              blocks: [
                {
                  id: 'logo',
                  kind: 'image',
                  x: 96,
                  y: 96,
                  w: 400,
                  h: 200,
                  props: { asset: 'kit:logo', fit: 'contain' },
                },
                {
                  id: 'sponsors',
                  kind: 'sponsors',
                  x: 96,
                  y: 800,
                  w: 1728,
                  h: 160,
                  props: { layout: 'strip' },
                },
              ],
            },
          }),
          { slate_id: 7 },
        ),
      ],
      PAGE,
      new Set(),
      { [hash]: DARK_CUTOUT },
    );
    const slate = page.locator('.bc-screen .bc-slate');
    await expect(slate.locator('[data-block="logo"] img')).toBeVisible();
    await expect(
      slate.locator('.bc-slate-plate[data-plate="dark"] img'),
    ).toBeVisible();
    // No kit background: the theme's frame shows.
    await expect(slate.locator('.bc-slate-bg')).toHaveCount(0);
    expect(kitReads.length).toBeGreaterThan(0);
    expect(kitReads.every((key) => key === KEY)).toBe(true);
    expect(leaked).toEqual([]);
  });

  /** The studio pack's text for `key` in `locale`. */
  const words = (locale: string) => {
    const pack = readFileSync(
      new URL(`../../i18n/${locale}.toml`, import.meta.url),
      'utf8',
    );
    const table = new Map(
      [...pack.matchAll(/^'([^']+)' = '(.*)'$/gm)].map((m) => [m[1], m[2]]),
    );
    return (key: string) => table.get(key) ?? key;
  };

  for (const template of TEMPLATES) {
    for (const locale of ['en', 'zh-CN']) {
      for (const withKit of [false, true]) {
        test(`the ${template.id} template draws whole on air (${locale}, ${withKit ? 'with' : 'without'} a kit)`, async ({
          page,
        }, info) => {
          const hash = 'a'.repeat(64);
          await page.addInitScript((lang) => {
            if (lang !== 'en') localStorage.setItem('broccoli-locale', lang);
          }, locale);
          const slate = instantiate(template, words(locale));
          expect(slate).not.toBeNull();
          await open(page, [
            studio('GET /show', () => show('slate', { slate: 7, version: 2 })),
            studio('GET /kit', () => ({
              version: 1,
              kit: withKit
                ? {
                    // The fixture logo sits on a white square, as many
                    // sponsors' files do.
                    logo: hash,
                    sponsors: Array.from({ length: 6 }, () => ({
                      asset: hash,
                      luma: 0.8,
                    })),
                    tone: 'dark',
                  }
                : { sponsors: [], tone: 'dark' },
            })),
            studio(
              'GET /slates/{slate_id}',
              () => ({ id: 7, name: template.id, version: 2, slate: slate! }),
              { slate_id: 7 },
            ),
          ]);
          const frame = page.locator('.bc-screen .bc-slate');
          await expect(frame.locator('.bc-slate-block').first()).toBeVisible();
          await page.evaluate(() => document.fonts.ready);
          // Every text the template sets fits its block whole.
          await expect(frame.locator('.bc-slate-text.clamped')).toHaveCount(0);
          // An empty kit draws no picture, and no broken one.
          const sponsors = slate!.blocks.some((b) => b.kind === 'sponsors');
          const logos = slate!.blocks.filter((b) => b.kind === 'image').length;
          await expect(frame.locator('img')).toHaveCount(
            withKit ? logos + (sponsors ? 6 : 0) : 0,
          );
          // The kit logo, on its white ground, sits on a card, as each
          // sponsor's does.
          await expect(frame.locator('[data-plate="card"]')).toHaveCount(
            withKit ? logos + (sponsors ? 6 : 0) : 0,
          );
          await page.screenshot({
            path: info.outputPath(
              `${template.id}-${locale}-${withKit ? 'kit' : 'nokit'}.png`,
            ),
          });
        });
      }
    }
  }

  for (const locale of ['en', 'zh-CN']) {
    test(`the contest so far charts only what the frozen board shows (${locale})`, async ({
      page,
    }, info) => {
      await page.addInitScript((lang) => {
        if (lang !== 'en') localStorage.setItem('broccoli-locale', lang);
      }, locale);
      const frozen = board(true);
      const template = TEMPLATES.find((t) => t.id === 'so-far')!;
      const slate = instantiate(template, words(locale));
      await open(page, [
        studio('GET /show', () => show('slate', { slate: 7, version: 2 })),
        ['GET', at(`${FEED}/board`), () => frozen],
        studio(
          'GET /slates/{slate_id}',
          () => ({ id: 7, name: 'so-far', version: 2, slate: slate! }),
          { slate_id: 7 },
        ),
      ]);
      const bars = page.locator('[data-chart="problems"]');
      const want = problemBars(frozen)!;
      await expect(bars.locator('[data-problem]')).toHaveCount(want.length);
      for (const line of want.slice(0, 3)) {
        await expect(
          bars.locator(`[data-problem="${line.label}"] .count`),
        ).toHaveText(`${line.solved} / ${line.tried}`);
      }
      // A try the board holds back, with no shown result, counts nowhere.
      const cells = frozen.rows.flatMap((row) => row.cells);
      const held = cells.filter(
        (cell) => cell.status === 'pending' && !cell.rejected,
      ).length;
      expect(held).toBeGreaterThan(0);
      const everyTry = cells.filter((cell) => cell.status !== 'untried').length;
      expect(want.reduce((sum, line) => sum + line.tried, 0)).toBe(
        everyTry - held,
      );
      const solves = page.locator('[data-chart="solves"]');
      await expect(solves.locator('.held')).toHaveCount(1);
      await expect(solves.locator('.note')).toBeVisible();
      await settled(page);
      await page.screenshot({ path: info.outputPath(`so-far-${locale}.png`) });
    });
  }

  test('a floor map lights no seat while every team is level at zero', async ({
    page,
  }) => {
    const level = board(false, { teams: 240 });
    for (const row of level.rows) {
      row.rank = 1;
      row.solved = 0;
      row.penalty_minutes = 0;
      row.cells = row.cells.map(() => ({ status: 'untried' as const }));
    }
    const template = TEMPLATES.find((t) => t.id === 'floor')!;
    const slate = instantiate(template, words('en'));
    await open(page, [
      studio('GET /show', () => show('slate', { slate: 7, version: 2 })),
      ['GET', at(`${FEED}/board`), () => level],
      studio('GET /floor', () => floor(240)),
      studio(
        'GET /slates/{slate_id}',
        () => ({ id: 7, name: 'floor', version: 2, slate: slate! }),
        { slate_id: 7 },
      ),
    ]);
    const map = page.locator('.bc-floor');
    await expect(map.locator('.seat')).toHaveCount(240);
    await expect(map.locator('.seat[data-top]')).toHaveCount(0);
    await expect(map.locator('.legend i[data-top]')).toHaveCount(0);
    // No team has a result: the seats name the teams and nothing else.
    await expect(map.locator('.seat .figure')).toHaveCount(0);
  });

  for (const locale of ['en', 'zh-CN']) {
    test(`240 seats in three rooms fit the floor map, the board's top three marked (${locale})`, async ({
      page,
    }, info) => {
      await page.addInitScript((lang) => {
        if (lang !== 'en') localStorage.setItem('broccoli-locale', lang);
      }, locale);
      const frozen = board(true, { teams: 240 });
      // Some teams have a short name, which the seat shows instead.
      frozen.rows.forEach((row, i) => {
        if (i % 3 === 0) {
          (row as { short_name?: string }).short_name = `NEU-${i + 1}`;
        }
      });
      const template = TEMPLATES.find((t) => t.id === 'floor')!;
      const slate = instantiate(template, words(locale));
      await open(page, [
        studio('GET /show', () => show('slate', { slate: 7, version: 2 })),
        ['GET', at(`${FEED}/board`), () => frozen],
        studio('GET /floor', () => floor(240)),
        studio(
          'GET /slates/{slate_id}',
          () => ({ id: 7, name: 'floor', version: 2, slate: slate! }),
          { slate_id: 7 },
        ),
      ]);
      const map = page.locator('.bc-floor');
      await expect(map.locator('.seat')).toHaveCount(240);
      await expect(map.locator('.room')).toHaveCount(3);
      await expect(map.locator('.seat[data-top]')).toHaveCount(3);
      // The top three are the board's.
      for (const row of frozen.rows.slice(0, 3)) {
        await expect(
          map.locator(`.seat[data-team="${row.user_id}"]`),
        ).toHaveAttribute('data-top', String(row.rank));
      }
      await expect(
        map.locator(`.seat[data-team="${frozen.rows[3]!.user_id}"] .name`),
      ).toHaveText('NEU-4');
      // No name is cut: one too wide for its seat gives way to the seat's
      // own label.
      const cut = await map
        .locator('.seat .name')
        .evaluateAll((all) =>
          all.flatMap((el) =>
            el.scrollWidth > el.clientWidth + 0.5 ? [el.textContent] : [],
          ),
        );
      expect(cut).toEqual([]);
      // Every seat sits inside the block, none over another.
      const boxes = await map
        .locator('.seat')
        .evaluateAll((all) =>
          all.map((el) => el.getBoundingClientRect().toJSON() as DOMRect),
        );
      const frame = (await map.boundingBox())!;
      for (const box of boxes) {
        expect(box.left).toBeGreaterThanOrEqual(frame.x - 0.5);
        expect(box.right).toBeLessThanOrEqual(frame.x + frame.width + 0.5);
        expect(box.bottom).toBeLessThanOrEqual(frame.y + frame.height + 0.5);
      }
      const overlaps = boxes.filter((a, i) =>
        boxes.some(
          (b, j) =>
            j > i &&
            a.left < b.right - 0.5 &&
            b.left < a.right - 0.5 &&
            a.top < b.bottom - 0.5 &&
            b.top < a.bottom - 0.5,
        ),
      );
      expect(overlaps).toEqual([]);
      await settled(page);
      await page.screenshot({ path: info.outputPath(`floor-${locale}.png`) });
    });
  }

  /** A venue's delivery feed, served by a plugin the map knows only from the
      contest's feed lookup. */
  const DESK_PLUGIN = 'venue-desk';
  const DELIVERIES = `/p/${DESK_PLUGIN}/api/plugins/${DESK_PLUGIN}/contests/1/deliveries`;
  const DESK_NAMES = {
    en: { [`${DESK_PLUGIN}.feed.deliveries`]: 'Balloons' },
    'zh-CN': { [`${DESK_PLUGIN}.feed.deliveries`]: '气球' },
  };
  const COLOURS = [
    '#e53935',
    '#fb8c00',
    '#fdd835',
    '#43a047',
    '#1e88e5',
    '#8e24aa',
    '#f5f5f5',
    '#ec407a',
    '#00acc1',
    '#6d4c41',
    '#7cb342',
    '#3949ab',
    '#c0ca33',
  ];
  /** What the feed answers over `served`, as a busy hour looks: every
      twenty-fourth team's first solved problem on its way (ten at 240
      teams), every third team's next two at the seat, and every one of the
      leader's at its seat; and two entries the board does not show solved,
      which must not draw. `extra` adds entries, `version` names the list. */
  function deliveriesOver(
    served: ReturnType<typeof board>,
    { version = 'v1', extra = [] as Record<string, unknown>[] } = {},
  ) {
    const list: Record<string, unknown>[] = [];
    served.rows.forEach((row, i) => {
      const solved = row.cells.flatMap((cell, j) =>
        cell.status === 'solved' ? [j] : [],
      );
      const add = (j: number | undefined, state: string) => {
        if (j === undefined) return;
        list.push({
          user_id: row.user_id,
          problem_id: served.problems[j]!.id,
          state,
        });
      };
      if (i % 24 === 0) add(solved[0], 'out');
      if (i === 0) solved.slice(1).forEach((j) => add(j, 'handed'));
      else if (i % 3 === 0) solved.slice(1, 3).forEach((j) => add(j, 'handed'));
      else if (i % 9 === 1) add(solved[1], 'handed');
    });
    const pending = served.rows.findIndex((row) =>
      row.cells.some((cell) => cell.status === 'pending'),
    );
    const row = served.rows[pending]!;
    const j = row.cells.findIndex((cell) => cell.status === 'pending');
    list.push(
      {
        user_id: row.user_id,
        problem_id: served.problems[j]!.id,
        state: 'out',
      },
      { user_id: 99_999, problem_id: 100, state: 'out' },
      ...extra,
    );
    const colors = Object.fromEntries(
      served.problems.map((p, k) => [String(p.id), COLOURS[k]]),
    );
    return {
      body: { version, colors, deliveries: list },
      list,
      colors,
      frozen: { user_id: row.user_id, problem: served.problems[j]!.id },
    };
  }

  /** The feed the floor map's tests serve: the lookup lists it, and its
      answers come from `answer`, given the version the map holds. */
  function deliveryRoutes(
    answer: (held: string | null) => unknown,
  ): [string, RegExp, (url: URL) => unknown][] {
    return [
      [
        'GET',
        /^\/contests\/1\/feeds$/,
        () => [
          {
            plugin_id: DESK_PLUGIN,
            kind: 'deliveries',
            path: `/api/plugins/${DESK_PLUGIN}/contests/1/deliveries`,
            label: `${DESK_PLUGIN}.feed.deliveries`,
          },
        ],
      ],
      [
        'GET',
        at(DELIVERIES),
        (url: URL) => answer(url.searchParams.get('version')),
      ],
    ];
  }

  /** What a floor map draws for its deliveries, per seat: each mark's
      key, state and box, the "+n" it counts, and the boxes of the seat, its
      name and figure. */
  async function drawnMarks(page: Page) {
    return page.locator('.bc-floor .seat').evaluateAll((seats) =>
      seats.flatMap((seat) => {
        const marks = Array.from(
          seat.querySelectorAll<HTMLElement>('.marks i'),
        );
        const more = seat.querySelector<HTMLElement>('.marks em');
        if (marks.length === 0 && !more) return [];
        const box = (el: Element | null) => {
          if (!el) return null;
          const r = el.getBoundingClientRect();
          return { x: r.x, y: r.y, w: r.width, h: r.height };
        };
        return [
          {
            team: Number((seat as HTMLElement).dataset.team),
            top: (seat as HTMLElement).dataset.top ?? null,
            seat: box(seat)!,
            name: box(seat.querySelector('.name')),
            nameText: seat.querySelector('.name')?.textContent ?? '',
            figure: box(seat.querySelector('.figure')),
            marks: marks.map((m) => ({
              key: m.dataset.run!,
              state: m.dataset.state!,
              box: box(m)!,
              fill: getComputedStyle(m).backgroundColor,
              ring: getComputedStyle(m, '::before').borderTopColor,
            })),
            more: more ? Number(more.dataset.more) : 0,
            moreBox: box(more),
          },
        ];
      }),
    );
  }

  for (const locale of ['en', 'zh-CN']) {
    test(`deliveries draw inside their seats on the floor map, only where the board shows a solve (${locale})`, async ({
      page,
    }, info) => {
      await page.addInitScript((lang) => {
        if (lang !== 'en') localStorage.setItem('broccoli-locale', lang);
      }, locale);
      const frozen = board(true, { teams: 240 });
      const first = deliveriesOver(frozen);
      // A balloon sent out after the map is on air: the first of Hall A's
      // teams with a solve that is neither on its way nor at the seat.
      const hallA = new Set(
        floor(240)
          .places.filter((p) => p.room === 'Hall A')
          .map((p) => p.user_id),
      );
      const listed = new Set(
        first.list.map((d) => `${d.user_id}:${d.problem_id}`),
      );
      const sent = frozen.rows.flatMap((row) =>
        hallA.has(row.user_id)
          ? row.cells.flatMap((cell, j) =>
              cell.status === 'solved' &&
              !listed.has(`${row.user_id}:${frozen.problems[j]!.id}`)
                ? [
                    {
                      user_id: row.user_id,
                      problem_id: frozen.problems[j]!.id,
                      state: 'out',
                    },
                  ]
                : [],
            )
          : [],
      )[3]!;
      const second = deliveriesOver(frozen, { version: 'v2', extra: [sent] });
      let served = first;
      const asked: (string | null)[] = [];
      const template = TEMPLATES.find((t) => t.id === 'floor')!;
      const slate = instantiate(template, words(locale))!;
      const map = slate.blocks.find((b) => b.kind === 'floor')!;
      Object.assign(map.props, {
        room: 'Hall A',
        deliveries: DESK_PLUGIN,
        desk_row: 1,
        desk_col: 1,
      });
      const { keyed } = await open(
        page,
        [
          studio('GET /show', () => show('slate', { slate: 7, version: 2 })),
          ['GET', at(`${FEED}/board`), () => frozen],
          studio('GET /floor', () => floor(240)),
          studio(
            'GET /slates/{slate_id}',
            () => ({ id: 7, name: 'floor', version: 2, slate: slate! }),
            { slate_id: 7 },
          ),
          ...deliveryRoutes((held) => {
            asked.push(held);
            return held === served.body.version
              ? { version: held }
              : served.body;
          }),
        ],
        PAGE,
        new Set(),
        {},
        false,
        DESK_NAMES,
      );
      const floorMap = page.locator('.bc-floor');
      await expect(floorMap.locator('.room')).toHaveCount(1);
      await expect(floorMap.locator('.desk')).toBeVisible();
      const drawn = first.list.filter(
        (d) =>
          hallA.has(d.user_id as number) &&
          !(
            d.user_id === first.frozen.user_id &&
            d.problem_id === first.frozen.problem
          ) &&
          d.user_id !== 99_999,
      );
      expect(drawn.length).toBeGreaterThan(20);
      await expect(floorMap.locator('.marks').first()).toBeVisible();
      // No lines: every mark sits in its seat.
      await expect(floorMap.locator('svg, line')).toHaveCount(0);
      const seats = await drawnMarks(page);
      // Every delivery the board shows solved is a mark or counted in "+n".
      expect(seats.reduce((sum, s) => sum + s.marks.length + s.more, 0)).toBe(
        drawn.length,
      );
      // A cell the frozen board shows pending draws nothing, whatever the
      // feed says.
      expect(seats.flatMap((s) => s.marks.map((m) => m.key))).not.toContain(
        `${first.frozen.user_id}:${first.frozen.problem}`,
      );
      for (const s of seats) {
        for (const m of [...s.marks.map((m) => m.box), s.moreBox]) {
          if (!m) continue;
          // Inside the tile, along its bottom edge, under the name.
          expect(m.x).toBeGreaterThanOrEqual(s.seat.x);
          expect(m.x + m.w).toBeLessThanOrEqual(s.seat.x + s.seat.w + 0.5);
          expect(m.y + m.h).toBeLessThanOrEqual(s.seat.y + s.seat.h);
          expect(m.y).toBeGreaterThan(s.seat.y + s.seat.h / 2);
          if (s.name)
            expect(m.y).toBeGreaterThanOrEqual(s.name.y + s.name.h - 2);
          if (s.figure) {
            expect(m.y).toBeGreaterThanOrEqual(s.figure.y + s.figure.h - 2);
          }
        }
        // Each mark in its problem's colour: filled at the seat, a ring on
        // its way.
        for (const m of s.marks) {
          const problem = Number(m.key.split(':')[1]);
          const colour = hexToRgb(first.colors[String(problem)]!);
          if (m.state === 'handed') expect(m.fill).toBe(colour);
          else {
            expect(m.ring).toBe(colour);
            expect(m.fill).toBe('rgba(0, 0, 0, 0)');
          }
        }
      }
      // The leader's eleven solves: as many as fit, then "+n"; its rank and
      // count stay readable above them.
      const leader = seats.find((s) => s.team === frozen.rows[0]!.user_id);
      if (leader) {
        expect(leader.top).toBe('1');
        expect(leader.more).toBeGreaterThan(0);
        expect(leader.figure).not.toBeNull();
        expect(leader.figure!.h).toBeGreaterThan(0);
      }
      expect(seats.some((s) => s.top !== null)).toBe(true);
      // The legend: a ring for on the way, a dot for at the seat, named by
      // the feed's own label, and no colours to list.
      const name = locale === 'en' ? 'Balloons' : '气球';
      const legend = floorMap.locator('.legend');
      await expect(legend.locator('i[data-run="out"]')).toBeVisible();
      await expect(legend.locator('i[data-run="handed"]')).toBeVisible();
      await expect(legend).toContainText(name);
      // The feed is read with the screen's key, then with the version held.
      expect(keyed.some((url) => url.includes('/deliveries'))).toBe(true);
      await page.clock.runFor(6_000);
      await expect.poll(() => asked.includes('v1')).toBe(true);
      // Nothing has been sent out since the map went on air: no flight.
      await expect(floorMap.locator('.flight')).toHaveCount(0);
      await settled(page);
      await page.screenshot({
        path: info.outputPath(`floor-deliveries-${locale}.png`),
      });
      // A balloon goes out: one dot travels from the desk to its ring, once.
      // Each flight is recorded as it comes and goes, since the clock may
      // run past its whole life before the check looks.
      await floorMap.evaluate((map) => {
        const seen: string[] = [];
        (window as unknown as { flights: string[] }).flights = seen;
        new MutationObserver((changes) => {
          for (const change of changes) {
            for (const node of Array.from(change.addedNodes)) {
              const key = (node as HTMLElement).dataset?.flight;
              if (key) seen.push(key);
            }
            for (const node of Array.from(change.removedNodes)) {
              const key = (node as HTMLElement).dataset?.flight;
              if (key) seen.push(`gone ${key}`);
            }
          }
        }).observe(map, { childList: true, subtree: true });
      });
      const flights = () =>
        page.evaluate(
          () => (window as unknown as { flights: string[] }).flights,
        );
      served = second;
      const key = `${sent.user_id}:${sent.problem_id}`;
      await page.clock.runFor(5_000);
      await expect.poll(flights).toContain(key);
      const ring = floorMap.locator(`.marks i[data-run="${key}"]`);
      await expect(ring).toHaveAttribute('data-state', 'out');
      // It lands after its run and leaves the ring.
      await page.clock.runFor(1_500);
      await expect.poll(flights).toEqual([key, `gone ${key}`]);
      await expect(floorMap.locator('.flight')).toHaveCount(0);
      await expect(ring).toBeVisible();
      // The next read changes nothing: no flight again.
      await page.clock.runFor(5_000);
      await expect
        .poll(() => asked.filter((v) => v === 'v2').length)
        .toBeGreaterThanOrEqual(1);
      expect(await flights()).toEqual([key, `gone ${key}`]);
    });
  }

  test('balloons sent before the map went on air never fly, though the board is read after the deliveries', async ({
    page,
  }) => {
    const live = board(true, { teams: 240 });
    const { body } = deliveriesOver(live);
    const template = TEMPLATES.find((t) => t.id === 'floor')!;
    const slate = instantiate(template, words('en'))!;
    const map = slate.blocks.find((b) => b.kind === 'floor')!;
    Object.assign(map.props, {
      room: 'Hall A',
      deliveries: DESK_PLUGIN,
      desk_row: 1,
      desk_col: 1,
    });
    await page.addInitScript(() => {
      const seen: string[] = [];
      (window as unknown as { flights: string[] }).flights = seen;
      new MutationObserver((changes) => {
        for (const change of changes) {
          for (const node of Array.from(change.addedNodes)) {
            const key = (node as HTMLElement).dataset?.flight;
            if (key) seen.push(key);
          }
        }
      }).observe(document, { childList: true, subtree: true });
    });
    let boardUp = false;
    let asked = 0;
    await open(
      page,
      [
        studio('GET /show', () => show('slate', { slate: 7, version: 2 })),
        [
          'GET',
          at(`${FEED}/board`),
          () =>
            boardUp
              ? live
              : new ErrorReply(503, { code: 'NOT_YET', message: '' }),
        ],
        studio('GET /floor', () => floor(240)),
        studio(
          'GET /slates/{slate_id}',
          () => ({ id: 7, name: 'floor', version: 2, slate }),
          { slate_id: 7 },
        ),
        ...deliveryRoutes((held) => {
          asked += 1;
          return held === body.version ? { version: held } : body;
        }),
      ],
      PAGE,
      new Set(),
      {},
      false,
      DESK_NAMES,
    );
    const floorMap = page.locator('.bc-floor');
    await expect(floorMap.locator('.seat').first()).toBeVisible();
    await expect.poll(() => asked).toBeGreaterThan(0);
    await page.clock.runFor(6_000);
    await expect(floorMap.locator('.marks')).toHaveCount(0);
    boardUp = true;
    await page.clock.runFor(10_000);
    await expect(
      floorMap.locator('.marks i[data-state="out"]').first(),
    ).toBeVisible();
    expect(
      await page.evaluate(
        () => (window as unknown as { flights: string[] }).flights,
      ),
    ).toEqual([]);
  });

  for (const locale of ['en', 'zh-CN']) {
    test(`every room at 240 seats: deliveries draw inside the seats, and a feed that refuses draws nothing (${locale})`, async ({
      page,
    }, info) => {
      await page.addInitScript((lang) => {
        if (lang !== 'en') localStorage.setItem('broccoli-locale', lang);
      }, locale);
      const frozen = board(true, { teams: 240 });
      const { body, list } = deliveriesOver(frozen);
      const template = TEMPLATES.find((t) => t.id === 'floor')!;
      const slate = instantiate(template, words(locale))!;
      const map = slate.blocks.find((b) => b.kind === 'floor')!;
      Object.assign(map.props, {
        deliveries: DESK_PLUGIN,
        desk_row: 1,
        desk_col: 1,
      });
      let refuse = false;
      await open(
        page,
        [
          studio('GET /show', () => show('slate', { slate: 7, version: 2 })),
          ['GET', at(`${FEED}/board`), () => frozen],
          studio('GET /floor', () => floor(240)),
          studio(
            'GET /slates/{slate_id}',
            () => ({ id: 7, name: 'floor', version: 2, slate: slate! }),
            { slate_id: 7 },
          ),
          ...deliveryRoutes(() =>
            refuse
              ? new ErrorReply(403, {
                  code: 'venue-desk.DELIVERIES_HIDDEN',
                  message: '',
                })
              : body,
          ),
        ],
        PAGE,
        new Set(),
        {},
        false,
        DESK_NAMES,
      );
      const floorMap = page.locator('.bc-floor');
      await expect(floorMap.locator('.seat')).toHaveCount(240);
      await expect(floorMap.locator('.room')).toHaveCount(3);
      // A desk by row and column belongs to one room: with every room drawn
      // there is none, and nothing travels.
      await expect(floorMap.locator('.desk')).toHaveCount(0);
      await expect(floorMap.locator('.marks i').first()).toBeVisible();
      // Marks fade in as their seats make room: measured once they have.
      await settled(page);
      const seats = await drawnMarks(page);
      const out = seats
        .flatMap((s) => s.marks)
        .filter((m) => m.state === 'out');
      const handed = seats
        .flatMap((s) => s.marks)
        .filter((m) => m.state === 'handed');
      // About ten on their way and about a hundred and fifty at the seat.
      expect(out.length).toBe(list.filter((d) => d.state === 'out').length - 2);
      expect(out.length).toBeGreaterThanOrEqual(9);
      expect(
        handed.length + seats.reduce((sum, s) => sum + s.more, 0),
      ).toBeGreaterThanOrEqual(140);
      // A seat's name stays readable with its marks on.
      for (const s of seats) {
        expect(s.nameText).not.toBe('');
        for (const m of s.marks) {
          if (s.name)
            expect(m.box.y).toBeGreaterThanOrEqual(s.name.y + s.name.h - 2);
        }
      }
      await settled(page);
      await page.screenshot({
        path: info.outputPath(`floor-deliveries-every-room-${locale}.png`),
      });
      // The feed refuses the key: its marks go on the next read, the map stays.
      refuse = true;
      await page.clock.runFor(6_000);
      await expect(floorMap.locator('.marks')).toHaveCount(0);
      await expect(floorMap.locator('.seat')).toHaveCount(240);
    });
  }

  /** Opens the standings template over `served`, in `locale`. */
  async function standings(
    page: Page,
    locale: string,
    served: ReturnType<typeof board>,
  ) {
    await page.addInitScript((lang) => {
      if (lang !== 'en') localStorage.setItem('broccoli-locale', lang);
    }, locale);
    const template = TEMPLATES.find((t) => t.id === 'standings')!;
    const slate = instantiate(template, words(locale));
    await open(
      page,
      [
        studio('GET /show', () => show('slate', { slate: 7, version: 2 })),
        ['GET', at(`${FEED}/board`), () => served],
        studio(
          'GET /slates/{slate_id}',
          () => ({ id: 7, name: 'standings', version: 2, slate: slate! }),
          { slate_id: 7 },
        ),
      ],
      PAGE,
      new Set(),
      {},
      // The pages turn on server time, which follows the page's clock.
      true,
    );
    const tiles = page.locator('.bc-tiles');
    if (served.full) await expect(tiles.locator('.tile').first()).toBeVisible();
    return tiles;
  }

  /** Moves the page's fixed time on `ms`, the way the server's clock moves,
      and lets the screen draw the new time. */
  async function later(page: Page, ms: number) {
    const now = await page.evaluate(() => Date.now());
    await page.clock.setFixedTime(now + ms);
    await page.clock.runFor(500);
  }

  /** Lets the tiles turn until page `n` (from 0) is on screen. */
  async function turnTo(page: Page, n: number) {
    const tiles = page.locator('.bc-tiles');
    for (let i = 0; i < 12; i++) {
      if ((await tiles.getAttribute('data-page')) === String(n)) return;
      await later(page, 8_000);
    }
    await expect(tiles).toHaveAttribute('data-page', String(n));
  }

  test('a board level at zero, as before the start, puts no team on the podium', async ({
    page,
  }) => {
    const level = board(false, { teams: 213 });
    for (const row of level.rows) {
      row.rank = 1;
      row.solved = 0;
      row.penalty_minutes = 0;
      row.cells = row.cells.map(() => ({ status: 'untried' as const }));
    }
    const tiles = await standings(page, 'en', level);
    await expect(tiles.locator('.tile')).toHaveCount(24);
    await expect(tiles.locator('.tile[data-top]')).toHaveCount(0);
    // A rank everyone shares and a count of zero say nothing: each tile
    // names its team alone, in the board's own order.
    await expect(tiles.locator('.tile .rank').first()).toHaveText('');
    await expect(tiles.locator('.tile .figure').first()).toHaveText('');
    await expect(tiles.locator('.tile .name').first()).toHaveText(
      level.rows[0]!.display_name,
    );
  });

  for (const scene of ['board', 'team', 'split'] as const) {
    test(`before the start the ${scene} names the teams alone`, async ({
      page,
    }) => {
      const level = board(false, { teams: 213 });
      for (const row of level.rows) {
        row.rank = 1;
        row.solved = 0;
        row.penalty_minutes = 0;
        row.cells = row.cells.map(() => ({ status: 'untried' as const }));
      }
      const team = level.rows[0]!;
      await open(page, [
        studio('GET /show', () =>
          scene === 'board'
            ? show('board')
            : scene === 'split'
              ? show('split', {
                  teams: level.rows.slice(0, 4).map((r) => r.user_id),
                })
              : show('team', { team: team.user_id }),
        ),
        ['GET', at(`${FEED}/board`), () => level],
      ]);
      const screen = page.locator('.bc-screen');
      if (scene === 'board') {
        await expect(screen.locator('.board .row')).not.toHaveCount(0);
        for (const cell of ['.rank', '.num', '.pen']) {
          await expect(
            screen.locator(`.board .row ${cell}`).first(),
          ).toHaveText('');
        }
        // The runs beside it name no place either.
        await expect(screen.locator('.ticker .rank').first()).toHaveText('');
      } else if (scene === 'split') {
        await expect(screen.locator('.split .plate')).toHaveCount(4);
        // No place yet: the plate's rank is empty and draws no box.
        const rank = screen.locator('.split .plate .rank').first();
        await expect(rank).toHaveText('');
        await expect(rank).toHaveCSS('background-color', 'rgba(0, 0, 0, 0)');
      } else {
        await expect(screen.locator('.tc .name')).toHaveText(team.display_name);
        await expect(screen.locator('.tc .rank')).toHaveCount(0);
        // The name takes the room the rank box leaves: the card's width.
        const id = await screen.locator('.tc .id').boundingBox();
        const txt = await screen.locator('.tc .id .txt').boundingBox();
        expect(txt!.width).toBeGreaterThan(id!.width * 0.9);
        await expect(screen.locator('.tc .score b')).toHaveCount(0);
      }
    });
  }

  for (const locale of ['en', 'zh-CN']) {
    test(`213 teams page through the tile scoreboard in rank order, the top page longest (${locale})`, async ({
      page,
    }, info) => {
      const live = board(false, { teams: 213 });
      const tiles = await standings(page, locale, live);
      await expect(tiles).toHaveAttribute('data-pages', '9');
      await turnTo(page, 0);
      await expect(tiles.locator('.tile')).toHaveCount(24);
      // Ranks fill down each column, the medal ranks in their boxes.
      await expect(tiles.locator('.tile .rank').first()).toHaveText('1');
      await expect(
        tiles.locator('.col').nth(1).locator('.rank').first(),
      ).toHaveText('9');
      await expect(tiles.locator('.tile[data-top]')).toHaveCount(3);
      // Each column has the problem letters over its cells.
      await expect(
        tiles.locator('.col').first().locator('.letters span'),
      ).toHaveText(live.problems.map((p) => p.label));
      await expect(
        tiles.locator('.tile').first().locator('.cells i'),
      ).toHaveCount(live.problems.length);
      const top = live.rows[0]!;
      await expect(
        tiles.locator('.tile').first().locator('.figure'),
      ).toHaveText(`${top.solved}${top.penalty_minutes}`);
      await expect(tiles.locator('.range')).toHaveText(
        locale === 'en' ? '1–24 of 213' : '第 1–24 名，共 213 队',
      );
      // Live: no freeze line, and the legend names no held cell.
      await expect(tiles.locator('.state span')).toHaveCount(0);
      await expect(tiles.locator('.legend i[data-cell="pending"]')).toHaveCount(
        0,
      );
      await settled(page);
      await page.screenshot({
        path: info.outputPath(`tiles-live-${locale}.png`),
      });
      // The first page holds for two turns, then the next 24 come up.
      await later(page, 8_000);
      await expect(tiles).toHaveAttribute('data-page', '0');
      await later(page, 8_000);
      await expect(tiles).toHaveAttribute('data-page', '1');
      await expect(tiles.locator('.tile .rank').first()).toHaveText('25');
      // The last page holds the rest.
      await turnTo(page, 8);
      await expect(tiles.locator('.tile')).toHaveCount(213 - 8 * 24);
      await expect(tiles.locator('.pages i[data-on]')).toHaveCount(9);
      await settled(page);
      await page.screenshot({
        path: info.outputPath(`tiles-last-${locale}.png`),
      });
    });

    test(`a board that lists only the reader's own row draws no tiles (${locale})`, async ({
      page,
    }) => {
      const own = board(false, { teams: 213 });
      own.full = false;
      own.rows = own.rows.slice(40, 41);
      const tiles = await standings(page, locale, own);
      await expect(page.locator('[data-block="title"]')).toBeVisible();
      await expect(tiles).toHaveCount(0);
    });

    test(`while frozen the tiles show a try after the freeze with no result (${locale})`, async ({
      page,
    }, info) => {
      const frozen = board(true, { teams: 213 });
      const tiles = await standings(page, locale, frozen);
      await turnTo(page, 2);
      await expect(tiles.locator('.state span')).toHaveText(
        locale === 'en' ? 'Frozen at 4:00' : '封榜于 4:00',
      );
      await expect(tiles.locator('.legend span').last()).toHaveText(
        locale === 'en' ? 'Tried after the freeze' : '封榜后提交',
      );
      // A held try is a cell of its own, never a result.
      const held = frozen.rows
        .slice(48, 72)
        .flatMap((row) => row.cells)
        .filter((cell) => cell.status === 'pending').length;
      expect(held).toBeGreaterThan(0);
      await expect(tiles.locator('.cells i[data-cell="pending"]')).toHaveCount(
        held,
      );
      await settled(page);
      await page.screenshot({
        path: info.outputPath(`tiles-frozen-${locale}.png`),
      });
    });

    test(`a scored contest's tiles show the score and partly scored cells (${locale})`, async ({
      page,
    }, info) => {
      const scoredBoard = board(false, { scored: true, teams: 213 });
      scoredBoard.problems = scoredBoard.problems.map((p) => ({
        ...p,
        max_score: 100,
      }));
      const tiles = await standings(page, locale, scoredBoard);
      await turnTo(page, 0);
      const top = scoredBoard.rows[0]!;
      await expect(
        tiles.locator('.tile').first().locator('.figure'),
      ).toHaveText(String(top.score));
      await expect(
        tiles.locator('.cells i[data-cell="partial"]').first(),
      ).toBeVisible();
      // Only what appears: a scored board has no tried-and-failed cells.
      await expect(
        tiles.locator('.legend i[data-cell="rejected"]'),
      ).toHaveCount(0);
      await settled(page);
      await page.screenshot({
        path: info.outputPath(`tiles-scored-${locale}.png`),
      });
    });

    test(`long team names end in an ellipsis inside their tile (${locale})`, async ({
      page,
    }, info) => {
      const long = board(false, { teams: 213 });
      const names = [
        '北京理工大学计算机学院第一届程序设计竞赛冠军候选超长队名',
        'The Quick Brown Fox Jumps Over The Lazy Dog Again Team',
        '我们的队名非常非常非常非常非常长',
        'Supercalifragilisticexpialidocious University',
      ];
      long.rows.forEach((row, i) => {
        if (i % 2 === 0) row.display_name = names[(i / 2) % names.length]!;
      });
      const tiles = await standings(page, locale, long);
      await turnTo(page, 0);
      // The names run past the tile, cut at its edge, and the figure stays.
      const overflowing = await tiles
        .locator('.tile .name')
        .evaluateAll(
          (all) => all.filter((el) => el.scrollWidth > el.clientWidth).length,
        );
      expect(overflowing).toBeGreaterThan(0);
      const boxes = await tiles.locator('.tile').evaluateAll((all) =>
        all.map((el) => {
          const tile = el.getBoundingClientRect();
          const figure = el.querySelector('.figure')!.getBoundingClientRect();
          return figure.right <= tile.right + 0.5;
        }),
      );
      expect(boxes.every(Boolean)).toBe(true);
      await settled(page);
      await page.screenshot({
        path: info.outputPath(`tiles-long-${locale}.png`),
      });
    });
  }

  test('a floor map of one room takes its rows, columns and aisles, or a pasted grid', async ({
    page,
  }, info) => {
    const slateOf = (props: Record<string, unknown>): Slate => ({
      theme: 'default',
      background: { source: 'theme', fit: 'cover' },
      blocks: [
        {
          id: 'floor',
          kind: 'floor',
          x: 96,
          y: 96,
          w: 1728,
          h: 888,
          props: {
            room: 'Hall C',
            rows: 0,
            cols: 0,
            aisles: [],
            grid: '',
            ...props,
          },
        },
      ],
    });
    let slate = slateOf({ cols: 12, aisles: [4, 8] });
    let version = 2;
    await open(page, [
      studio('GET /show', () => show('slate', { slate: 7, version })),
      ['GET', at(`${FEED}/board`), () => board(false, { teams: 240 })],
      studio('GET /floor', () => floor(240)),
      studio(
        'GET /slates/{slate_id}',
        () => ({ id: 7, name: 'floor', version, slate }),
        { slate_id: 7 },
      ),
    ]);
    const map = page.locator('.bc-floor');
    await expect(map.locator('.room')).toHaveCount(1);
    await expect(map.locator('.seat')).toHaveCount(48);
    // Seat C01 first, C13 opens the second row of twelve.
    const left = (seat: string) =>
      map
        .locator(
          `.seat[data-team="${1000 + floor(240).places.findIndex((p) => p.seat === seat)}"]`,
        )
        .evaluate((el) => (el as HTMLElement).offsetLeft);
    expect(await left('C13')).toBe(await left('C01'));
    // An aisle after the fourth seat: a wider step there than between seats.
    const steps = [
      (await left('C02')) - (await left('C01')),
      (await left('C05')) - (await left('C04')),
    ];
    expect(steps[1]).toBeGreaterThan(steps[0]! * 1.3);
    await settled(page);
    await page.screenshot({ path: info.outputPath('floor-room.png') });

    // A grid pasted from the lab's spreadsheet, by hostname.
    slate = slateOf({
      grid: 'lab-c01\tlab-c02\t\tlab-c03\nlab-c04\t\t\tlab-c05',
    });
    version = 3;
    await page.clock.runFor(1_500);
    await expect(map.locator('.seat')).toHaveCount(5);
  });

  for (const locale of ['en', 'zh-CN']) {
    test(`a scored contest spreads its teams over the scores, with a legend of only what its bars show (${locale})`, async ({
      page,
    }, info) => {
      await page.addInitScript((lang) => {
        if (lang !== 'en') localStorage.setItem('broccoli-locale', lang);
      }, locale);
      const template = TEMPLATES.find((t) => t.id === 'so-far')!;
      const slate = instantiate(template, words(locale));
      const scoredBoard = board(false, { scored: true });
      scoredBoard.problems = scoredBoard.problems.map((p) => ({
        ...p,
        max_score: 100,
      }));
      await open(page, [
        studio('GET /show', () => show('slate', { slate: 7, version: 2 })),
        ['GET', at(`${FEED}/board`), () => scoredBoard],
        studio(
          'GET /slates/{slate_id}',
          () => ({ id: 7, name: 'so-far', version: 2, slate: slate! }),
          { slate_id: 7 },
        ),
      ]);
      await expect(page.locator('[data-chart="problems"]')).toBeVisible();
      // No solve line it cannot know: the teams by score stand in its place.
      await expect(page.locator('[data-chart="solves"]')).toHaveCount(0);
      const spread = scoreSpread(scoredBoard)!;
      const chart = page.locator('[data-chart="spread"]');
      await expect(chart.locator('[data-band]')).toHaveCount(
        spread.teams.length,
      );
      await expect(chart.locator('[data-band] .value')).toHaveText(
        spread.teams.filter((n) => n > 0).map(String),
      );
      // The axis steps evenly from 0, every label the same distance on.
      const edges = (await chart.locator('[data-edge]').allTextContents()).map(
        Number,
      );
      expect(edges[0]).toBe(0);
      expect(edges.length).toBeGreaterThan(2);
      expect(new Set(edges.slice(1).map((e, i) => e - edges[i]!)).size).toBe(1);
      const bars = problemBars(scoredBoard)!;
      const shown = [
        bars.some((b) => b.solved > 0),
        bars.some((b) => b.partial > 0),
        bars.some((b) => b.tried > b.solved + b.partial),
      ];
      const names =
        locale === 'en'
          ? ['Solved', 'Partly scored', 'Tried, not solved']
          : ['通过', '部分得分', '尝试未通过'];
      await expect(page.locator('.bc-chart-legend span')).toHaveText(
        names.filter((_, i) => shown[i]),
      );
      await settled(page);
      await page.screenshot({
        path: info.outputPath(`so-far-scored-${locale}.png`),
      });
    });
  }

  for (const locale of ['en', 'zh-CN']) {
    test(`the alignment grid, clock sync and motion check draw from the frame and the server clock (${locale})`, async ({
      page,
    }, info) => {
      await page.addInitScript((lang) => {
        if (lang !== 'en') localStorage.setItem('broccoli-locale', lang);
      }, locale);
      let pattern = 'grid';
      let version = 2;
      const slate = (): Slate => ({
        theme: 'default',
        background: { source: 'theme', fit: 'cover' },
        blocks: [
          pattern === 'grid'
            ? {
                id: 'p',
                kind: 'pattern',
                x: 0,
                y: 0,
                w: 1920,
                h: 1080,
                props: { pattern },
              }
            : {
                id: 'p',
                kind: 'pattern',
                x: 96,
                y: 96,
                w: 1728,
                h: 888,
                props: { pattern },
              },
        ],
      });
      await open(
        page,
        [
          studio('GET /show', () => show('slate', { slate: 7, version })),
          studio(
            'GET /slates/{slate_id}',
            () => ({ id: 7, name: 'patterns', version, slate: slate() }),
            { slate_id: 7 },
          ),
        ],
        PAGE,
        new Set(),
        {},
        true,
      );
      const grid = page.locator('[data-pattern="grid"]');
      await expect(grid.locator('.stripes')).toHaveCount(5);
      await expect(grid.locator('.edge')).toHaveCount(1);
      // The grid sits on the frame at 1:1.
      await settled(page);
      const box = (await grid.boundingBox())!;
      for (const [got, want] of [
        [box.x, 0],
        [box.y, 0],
        [box.width, 1920],
        [box.height, 1080],
      ] as const) {
        expect(got).toBeCloseTo(want, 1);
      }
      await page.screenshot({ path: info.outputPath(`grid-${locale}.png`) });

      pattern = 'sync';
      version = 3;
      await page.clock.setFixedTime(NOW + 1_234);
      await page.clock.runFor(1_500);
      const sync = page.locator('[data-pattern="sync"]');
      // The figures, the lit cell and the beat agree on the same instant
      // of the server clock, which the page estimates from the server's
      // answers.
      const ms = Number(
        (await sync.locator('.time b').textContent())!.split('.').pop(),
      );
      const tenth = String(Math.floor(ms / 100));
      await expect(sync).toHaveAttribute('data-tenth', tenth);
      await expect(sync.locator('.cells i[data-lit="true"]')).toHaveText(
        `.${tenth}`,
      );
      await expect(sync.locator('.beat')).toHaveAttribute(
        'data-on',
        String(tenth === '0'),
      );
      await settled(page);
      await page.screenshot({ path: info.outputPath(`sync-${locale}.png`) });
      // Step the clock a tenth at a time: in the first tenth of a second,
      // the beat lights. Both are read from one frame.
      const frame = () =>
        sync.evaluate((el) => ({
          tenth: el.getAttribute('data-tenth'),
          beat: el.querySelector('.beat')!.getAttribute('data-on'),
        }));
      let when = NOW + 1_234;
      let seen = await frame();
      for (let step = 0; step < 20 && seen.tenth !== '0'; step++) {
        when += 100;
        await page.clock.setFixedTime(when);
        await page.clock.runFor(50);
        seen = await frame();
      }
      expect(seen).toEqual({ tenth: '0', beat: 'true' });

      pattern = 'motion';
      version = 4;
      await page.clock.runFor(1_500);
      const motion = page.locator('[data-pattern="motion"]');
      await expect(motion).toBeVisible();
      await page.clock.runFor(1_000);
      // The page draws a frame about every 16 ms, so near 60 a second.
      const fps = Number(await motion.getAttribute('data-fps'));
      expect(fps).toBeGreaterThan(50);
      expect(fps).toBeLessThan(70);
      await expect(motion.locator('.cells i[data-lit="true"]')).toHaveCount(1);
      await settled(page);
      await page.screenshot({ path: info.outputPath(`motion-${locale}.png`) });
    });

    test(`a countdown shows its time apart in units, or in a ring that empties to the start (${locale})`, async ({
      page,
    }, info) => {
      await page.addInitScript((lang) => {
        if (lang !== 'en') localStorage.setItem('broccoli-locale', lang);
      }, locale);
      const template = TEMPLATES.find((t) => t.id === 'countdown')!;
      const made = instantiate(template, words(locale))!;
      let style: Record<string, unknown> = {
        mode: 'to_start',
        style: 'units',
      };
      let version = 2;
      const slate = () => ({
        ...made,
        blocks: made.blocks.map((b) =>
          b.id === 'clock' ? { ...b, props: { ...b.props, ...style } } : b,
        ),
      });
      await open(
        page,
        [
          studio('GET /show', () => show('slate', { slate: 7, version })),
          studio(
            'GET /slates/{slate_id}',
            () => ({ id: 7, name: 'countdown', version, slate: slate() }),
            { slate_id: 7 },
          ),
        ],
        PAGE,
        new Set(),
        {},
        true,
      );
      // The contest started an hour before NOW; this is 1:23:45 before it.
      const start = NOW - 60 * 60_000;
      await page.clock.setFixedTime(start - (83 * 60 + 45) * 1000);
      await page.clock.runFor(1_500);
      const units = page.locator('.bc-slate-units > div');
      await expect(units).toHaveCount(3);
      await expect(units.locator('b')).toHaveText(['1', '23', '45']);
      await expect(units.locator('span')).toHaveText(
        locale === 'en' ? ['hours', 'minutes', 'seconds'] : ['时', '分', '秒'],
      );
      // An hour of one figure leaves the same gaps: every group is as wide.
      const widths = await units.evaluateAll((all) =>
        all.map((el) => Math.round(el.getBoundingClientRect().width)),
      );
      expect(new Set(widths).size).toBe(1);
      await settled(page);
      await page.screenshot({
        path: info.outputPath(`countdown-units-${locale}.png`),
      });

      // Six minutes before the start, a ring over the last fifteen is
      // two fifths full.
      style = { mode: 'to_start', style: 'ring', span: 15 };
      version = 3;
      await page.clock.setFixedTime(start - 6 * 60_000);
      await page.clock.runFor(1_500);
      const ring = page.locator('.bc-slate-ring svg');
      await expect
        .poll(async () => Number(await ring.getAttribute('data-share')))
        .toBeCloseTo(0.4, 2);
      await expect(ring.locator('text')).toHaveText('06:00');
      await settled(page);
      await page.screenshot({
        path: info.outputPath(`countdown-ring-${locale}.png`),
      });
      // From the start the count says the contest is under way, in place
      // of a dead 00:00, and its label has left.
      const kicker = made.blocks.find((b) => b.id === 'kicker')!;
      const label = kicker.kind === 'text' ? kicker.props.text : '';
      await expect(page.getByText(label, { exact: true })).toBeVisible();
      await page.clock.setFixedTime(start);
      await page.clock.runFor(500);
      await expect(ring).toHaveCount(0);
      const under = locale === 'en' ? 'The contest is under way' : '比赛进行中';
      await expect(
        page
          .locator('.bc-screen .scene.in > .bc-slate')
          .getByText(under, { exact: true }),
      ).toBeVisible();
      await expect(page.getByText(label, { exact: true })).toHaveCount(0);
      await expect(page.getByText('00:00')).toHaveCount(0);
      await settled(page);
      await page.screenshot({
        path: info.outputPath(`countdown-after-start-${locale}.png`),
      });

      // A count to the end says the contest is over once it is, or the
      // words the slate gives it.
      style = { mode: 'to_end', style: 'digits' };
      version = 4;
      await page.clock.setFixedTime(start + 5 * 60 * 60_000 + 60_000);
      await page.clock.runFor(1_500);
      const over = locale === 'en' ? 'The contest is over' : '比赛已结束';
      await expect(
        page
          .locator('.bc-screen .scene.in > .bc-slate')
          .getByText(over, { exact: true }),
      ).toBeVisible();
      // So does a count to the start, once the contest is over too.
      style = { mode: 'to_start', style: 'digits' };
      version = 5;
      await page.clock.runFor(1_500);
      await expect(page.locator('.bc-slate-units')).toHaveCount(0);
      await expect(
        page
          .locator('.bc-screen .scene.in > .bc-slate')
          .getByText(over, { exact: true }),
      ).toBeVisible();
      style = {
        mode: 'to_end',
        style: 'units',
        after: 'See you at the awards',
      };
      version = 6;
      await page.clock.runFor(1_500);
      await expect(
        page
          .locator('.bc-screen .scene.in > .bc-slate')
          .getByText('See you at the awards', { exact: true }),
      ).toBeVisible();
      await expect(page.locator('.bc-slate-units')).toHaveCount(0);
    });

    for (const withScores of [false, true]) {
      test(`the leaders chart follows the board's first four${withScores ? ', by score in a scored contest' : ' up to the freeze'} (${locale})`, async ({
        page,
      }, info) => {
        await page.addInitScript((lang) => {
          if (lang !== 'en') localStorage.setItem('broccoli-locale', lang);
        }, locale);
        const template = TEMPLATES.find((t) => t.id === 'so-far')!;
        const made = instantiate(template, words(locale))!;
        const slate = {
          ...made,
          blocks: made.blocks.map((b) =>
            b.id === 'solves'
              ? { ...b, props: { chart: 'leaders' as const } }
              : b,
          ),
        };
        const feed = withScores ? board(false, { scored: true }) : board(true);
        if (withScores) {
          feed.problems = feed.problems.map((p) => ({ ...p, max_score: 100 }));
        }
        // One leader's name is longer than its row of the key has room for.
        feed.rows[1]!.display_name =
          locale === 'en'
            ? 'The Exceptionally Long Named University of Science and Technology Programming Team'
            : '一支名字特别特别特别长的大学计算机科学与技术学院程序设计竞赛代表队伍';
        await open(page, [
          studio('GET /show', () => show('slate', { slate: 7, version: 2 })),
          ['GET', at(`${FEED}/board`), () => feed],
          studio(
            'GET /slates/{slate_id}',
            () => ({ id: 7, name: 'so-far', version: 2, slate: slate! }),
            { slate_id: 7 },
          ),
        ]);
        const want = leaderLines(feed, 4)!;
        if (withScores) {
          const chart = page.locator('[data-chart="leader-scores"]');
          await expect(chart.locator('[data-leader] .value')).toHaveText(
            want.map((line) => String(line.total)),
          );
          // The names take the room they need before any is cut: only the
          // long one ends in an ellipsis.
          await expect(chart.locator('[data-leader] .label')).toHaveText(
            want.map((line, i) => (i === 1 ? /…$/ : line.name)),
          );
          // The bars start a fixed gap after the longest name as set.
          const gap = () =>
            chart.evaluate((svg) => {
              const right = Math.max(
                ...Array.from(svg.querySelectorAll('[data-leader] .label')).map(
                  (el) => el.getBoundingClientRect().right,
                ),
              );
              const bar = svg
                .querySelector('[data-leader] .track')!
                .getBoundingClientRect().left;
              return Math.round(bar - right);
            });
          await expect.poll(gap).toBeGreaterThanOrEqual(23);
          expect(await gap()).toBeLessThanOrEqual(26);
          await expect(page.locator('[data-chart="leaders"]')).toHaveCount(0);
        } else {
          const chart = page.locator('[data-chart="leaders"]');
          await expect(chart.locator('path[data-leader]')).toHaveCount(4);
          // Each line ends at what the board shows, a held try nowhere.
          // Each line ends in its board rank, which ties cannot blur.
          const labels = chart.locator('[data-leader-label] text');
          await expect(labels).toHaveText(
            want.map((line) => String(line.rank)),
          );
          await expect(chart.locator('.held')).toHaveCount(1);
          // No two counts overlap.
          const boxes = await labels.evaluateAll((all) =>
            all.map((el) => el.getBoundingClientRect().toJSON() as DOMRect),
          );
          for (const [i, a] of boxes.entries()) {
            for (const b of boxes.slice(i + 1)) {
              expect(a.bottom <= b.top + 0.5 || b.bottom <= a.top + 0.5).toBe(
                true,
              );
            }
          }
          // The key names the four in board order; a long name is cut
          // short with an ellipsis.
          const key = page.locator('[data-leader-key] b');
          await expect(key).toHaveText(want.map((line) => line.name));
          await expect(page.locator('[data-leader-key] em')).toHaveText(
            want.map((line) => String(line.rank)),
          );
          // The key gives each team's solved count and penalty.
          await expect(page.locator('[data-leader-key] small')).toHaveText(
            want.map((line) =>
              locale === 'en'
                ? `${line.total} solved, ${line.penalty} min`
                : `${line.total} 题，罚时 ${line.penalty}`,
            ),
          );
          const cut = await key.evaluateAll((all) =>
            all.flatMap((el, i) =>
              el.scrollWidth > el.clientWidth + 0.5 ? [i] : [],
            ),
          );
          expect(cut).toEqual([1]);
        }
        if (withScores) {
          // A long name is cut short with an ellipsis, inside the block.
          await expect(
            page.locator('[data-chart="leader-scores"]').getByText(/…$/),
          ).toHaveCount(1);
        }
        const block = await page
          .locator('[data-chart^="leader"]')
          .evaluate((el) => el.getBoundingClientRect().toJSON() as DOMRect);
        const right = await page
          .locator('[data-chart^="leader"] text')
          .evaluateAll((all) =>
            Math.max(...all.map((el) => el.getBoundingClientRect().right)),
          );
        expect(right).toBeLessThanOrEqual(block.right + 1);
        await settled(page);
        await page.screenshot({
          path: info.outputPath(
            `leaders-${withScores ? 'scored' : 'frozen'}-${locale}.png`,
          ),
        });
      });
    }
  }

  test('four teams tied for first draw no end labels, the key giving the rank', async ({
    page,
  }) => {
    const template = TEMPLATES.find((t) => t.id === 'so-far')!;
    const made = instantiate(template, words('en'))!;
    const slate = {
      ...made,
      blocks: made.blocks.map((b) =>
        b.id === 'solves' ? { ...b, props: { chart: 'leaders' as const } } : b,
      ),
    };
    const feed = board(true);
    const top = feed.rows[0]!;
    for (const row of feed.rows.slice(0, 4)) {
      row.rank = 1;
      row.solved = top.solved;
      row.penalty_minutes = top.penalty_minutes;
    }
    await open(page, [
      studio('GET /show', () => show('slate', { slate: 7, version: 2 })),
      ['GET', at(`${FEED}/board`), () => feed],
      studio(
        'GET /slates/{slate_id}',
        () => ({ id: 7, name: 'so-far', version: 2, slate: slate! }),
        { slate_id: 7 },
      ),
    ]);
    const chart = page.locator('[data-chart="leaders"]');
    await expect(chart.locator('path[data-leader]')).toHaveCount(4);
    await expect(chart.locator('[data-leader-label]')).toHaveCount(0);
    await expect(page.locator('[data-leader-key] em')).toHaveText([
      '1',
      '1',
      '1',
      '1',
    ]);
    // The swatch sits as close to the rank as the rank to the name.
    const gaps = await page
      .locator('[data-leader-key]')
      .first()
      .evaluate((el) => {
        const [i, em, b] = ['i', 'em', 'b'].map((tag) =>
          el.querySelector(tag)!.getBoundingClientRect(),
        );
        return [em!.left - i!.right, b!.left - em!.right];
      });
    expect(Math.abs(gaps[0]! - gaps[1]!)).toBeLessThanOrEqual(1);
  });

  test('the audio check plays on air in step with its meter, and stops when the slate leaves', async ({
    page,
  }) => {
    // Every audio context the page makes, to see it play and close.
    await page.addInitScript(() => {
      const made: AudioContext[] = [];
      const Real = window.AudioContext;
      window.AudioContext = class extends Real {
        constructor(options?: AudioContextOptions) {
          super(options);
          made.push(this);
        }
      };
      (window as unknown as { contexts: AudioContext[] }).contexts = made;
    });
    const template = TEMPLATES.find((t) => t.id === 'audio-check')!;
    const slate = instantiate(template, words('en'));
    let shot = show('slate', { slate: 7, version: 2 });
    await open(
      page,
      [
        studio('GET /show', () => shot),
        studio(
          'GET /slates/{slate_id}',
          () => ({ id: 7, name: 'audio-check', version: 2, slate: slate! }),
          { slate_id: 7 },
        ),
      ],
      PAGE,
      new Set(),
      {},
      true,
    );
    const tone = page.locator('.bc-pattern-tone');
    await expect(tone).toBeVisible();
    await expect(tone.locator('.note')).toHaveText(
      'The level holds only with this browser source at 0 dB in OBS.',
    );
    // Each step of the cycle lights only its channels, and every step
    // comes up in turn.
    const seen = new Set<string>();
    for (let i = 0; i < 3; i += 1) {
      const step = await tone.evaluate((el) => ({
        channel: el.getAttribute('data-channel')!,
        lit: Array.from(el.querySelectorAll('.meter')).map(
          (m) => m.querySelectorAll('i[data-lit="true"]').length,
        ),
      }));
      const want = { left: [28, 0], right: [0, 28], both: [28, 28] };
      expect(step.lit).toEqual(want[step.channel as keyof typeof want]);
      seen.add(step.channel);
      await page.clock.setFixedTime(NOW + (i + 1) * 2_000);
      await page.clock.runFor(300);
    }
    expect(seen.size).toBe(3);
    const states = () =>
      page.evaluate(() =>
        (window as unknown as { contexts: AudioContext[] }).contexts.map(
          (c) => c.state,
        ),
      );
    expect((await states()).length).toBe(1);
    expect(await states()).not.toContain('closed');
    shot = show('board');
    await page.clock.runFor(1_500);
    await expect(tone).toHaveCount(0);
    await expect.poll(states).toEqual(['closed']);
  });

  test('a logo on a ground of its own sits on a card of that colour, one cut out shows bare', async ({
    page,
  }, info) => {
    const onWhite = 'a'.repeat(64);
    const cutOut = 'b'.repeat(64);
    const onNavy = 'c'.repeat(64);
    const template = TEMPLATES.find((t) => t.id === 'sponsors')!;
    const slate = instantiate(template, words('en'));
    await open(
      page,
      [
        studio('GET /show', () => show('slate', { slate: 7, version: 2 })),
        studio('GET /kit', () => ({
          version: 1,
          kit: {
            logo: cutOut,
            sponsors: [
              { asset: onWhite, luma: 0.8 },
              { asset: cutOut, luma: 0.95 },
              { asset: onNavy, luma: 0.3 },
              { asset: 'd'.repeat(64), luma: 0.95 },
            ],
            tone: 'dark',
          },
        })),
        studio(
          'GET /slates/{slate_id}',
          () => ({ id: 7, name: 'sponsors', version: 2, slate: slate! }),
          { slate_id: 7 },
        ),
      ],
      PAGE,
      new Set(),
      { [cutOut]: CUTOUT, [onNavy]: ON_NAVY, ['d'.repeat(64)]: CUTOUT },
    );
    const frame = page.locator('.bc-screen .bc-slate');
    await expect(frame.locator('img')).toHaveCount(5);
    await expect(frame.locator('[data-plate="card"]')).toHaveCount(2);
    // The cut-out sponsors and the cut-out kit logo sit on nothing.
    await expect(
      frame.locator('.bc-slate-plate:not([data-plate])'),
    ).toHaveCount(3);
    await expect(frame.locator('.bc-slate-image')).toHaveCount(0);
    // A card takes the colour of the ground its logo fills its picture with.
    const cards = frame.locator('[data-plate="card"]');
    await expect
      .poll(() =>
        cards.evaluateAll((all) =>
          all.map((card) => getComputedStyle(card).backgroundColor),
        ),
      )
      .toEqual(['rgb(255, 255, 255)', 'rgb(16, 32, 96)']);
    await page.screenshot({ path: info.outputPath('cards-and-cutouts.png') });
  });

  test('a slate that is gone holds the frame with the text hold', async ({
    page,
  }) => {
    await open(page, [
      studio('GET /show', () => show('slate', { slate: 7, version: 2 })),
      studio(
        'GET /slates/{slate_id}',
        () =>
          new ErrorReply(404, { code: 'studio.NO_SUCH_SLATE', message: '' }),
        { slate_id: 7 },
      ),
    ]);
    await expect(page.locator('.bc-screen .hold')).toBeVisible();
    await expect(page.locator('.bc-screen .bc-slate')).toHaveCount(0);
  });

  /** A slate of one line of text and one picture. */
  const pictured = (): StoredSlate => ({
    id: 7,
    name: 'Break',
    version: 2,
    slate: {
      theme: 'default',
      background: { source: 'theme', fit: 'cover' },
      blocks: [
        {
          id: 'words',
          kind: 'text',
          x: 96,
          y: 96,
          w: 900,
          h: 216,
          props: {
            text: 'Back in ten minutes',
            role: 'title',
            align: 'start',
            weight: 'bold',
            colour: 'paper',
          },
        },
        {
          id: 'logo',
          kind: 'image',
          x: 1400,
          y: 400,
          w: 400,
          h: 400,
          props: { asset: 'a'.repeat(64), fit: 'contain' },
        },
      ],
    },
  });

  test('one failed read of a slate is asked again before anything stands in for it', async ({
    page,
  }) => {
    let reads = 0;
    await page.addInitScript(() => {
      const w = window as { holds?: number };
      w.holds = 0;
      new MutationObserver(() => {
        w.holds! += document.querySelectorAll('.bc-screen .hold').length;
      }).observe(document, { childList: true, subtree: true });
    });
    await open(page, [
      studio('GET /show', () => show('slate', { slate: 7, version: 2 })),
      studio(
        'GET /slates/{slate_id}',
        () => {
          reads += 1;
          return reads === 1
            ? new ErrorReply(503, { code: 'UNAVAILABLE', message: '' })
            : pictured();
        },
        { slate_id: 7 },
      ),
    ]);
    await page.clock.runFor(400);
    await expect(page.locator('.bc-screen .bc-slate')).toContainText(
      'Back in ten minutes',
    );
    expect(reads).toBe(2);
    expect(
      await page.evaluate(() => (window as { holds?: number }).holds),
    ).toBe(0);
  });

  test('a slate that could not be read is asked for until it is, and dissolves in over the text hold', async ({
    page,
  }) => {
    let up = false;
    await open(page, [
      studio('GET /show', () => show('slate', { slate: 7, version: 2 })),
      studio(
        'GET /slates/{slate_id}',
        () =>
          up
            ? pictured()
            : new ErrorReply(503, { code: 'UNAVAILABLE', message: '' }),
        { slate_id: 7 },
      ),
    ]);
    await page.clock.runFor(500);
    await expect(page.locator('.bc-screen .hold')).toBeVisible();
    up = true;
    // Stopped at their start, the two faces of the dissolve stay.
    await page.addStyleTag({
      content: '.bc-screen * { animation-play-state: paused !important; }',
    });
    await page.clock.runFor(3_000);
    await expect(page.locator('.bc-screen .in .bc-slate')).toContainText(
      'Back in ten minutes',
    );
    await expect(page.locator('.bc-screen .out .hold')).toHaveCount(1);
  });

  test('a slate the server is slow to answer holds the frame with the text hold until it comes', async ({
    page,
  }) => {
    let answer = () => {};
    const held = new Promise<void>((resolve) => (answer = resolve));
    let scene = 'board';
    await open(page, [
      studio('GET /show', () =>
        scene === 'board'
          ? show('board')
          : show('slate', { slate: 7, version: 2 }, 2),
      ),
      studio('GET /slates/{slate_id}', pictured, { slate_id: 7 }),
    ]);
    await page.route(/\/slates\/7\?version=2$/, async (route) => {
      await held;
      await route.fallback();
    });
    await expect(page.locator('.bc-screen .board')).toBeVisible();
    const asked = page.waitForRequest((r) => r.url().includes('version=2'));
    scene = 'slate';
    await page.clock.runFor(4_000);
    await asked;
    await page.clock.runFor(1_500);
    await expect(page.locator('.bc-screen .hold')).toBeVisible();
    answer();
    await expect(page.locator('.bc-screen .bc-slate')).toContainText(
      'Back in ten minutes',
    );
  });

  test('a slate updated on air stays up until its new version is read', async ({
    page,
  }) => {
    let version = 2;
    let take = () => {};
    const held = new Promise<void>((resolve) => (take = resolve));
    await open(page, [
      studio('GET /show', () => show('slate', { slate: 7, version }, version)),
      studio('GET /slates/{slate_id}', pictured, { slate_id: 7 }),
    ]);
    await page.route(/\/slates\/7\?version=3$/, async (route) => {
      await held;
      const next = pictured();
      Object.assign(next.slate.blocks[0]!.props, {
        text: 'Back in five minutes',
      });
      await route.fulfill({ json: { ...next, version: 3 } });
    });
    const slate = page.locator('.bc-screen .bc-slate');
    await expect(slate).toContainText('Back in ten minutes');
    const asked = page.waitForRequest((r) => r.url().includes('version=3'));
    version = 3;
    await page.clock.runFor(4_000);
    await asked;
    await settled(page);
    await expect(slate).toContainText('Back in ten minutes');
    take();
    await expect(page.locator('.bc-screen .in .bc-slate').last()).toContainText(
      'Back in five minutes',
    );
  });

  test('a slate on air is read once and stays while the server is down', async ({
    page,
  }) => {
    let reads = 0;
    await open(page, [
      studio('GET /show', () => show('slate', { slate: 7, version: 2 })),
      studio(
        'GET /slates/{slate_id}',
        () => {
          reads += 1;
          return reads === 1
            ? pictured()
            : new ErrorReply(503, { code: 'UNAVAILABLE', message: '' });
        },
        { slate_id: 7 },
      ),
    ]);
    // Its picture arriving redraws the slate without reading it again.
    const slate = page.locator('.bc-screen .bc-slate');
    await page.clock.runFor(1_000);
    await expect(slate.locator('[data-block="logo"] img')).toBeVisible();
    await page.clock.runFor(5_000);
    await expect(slate).toContainText('Back in ten minutes');
    await expect(page.locator('.bc-screen .hold')).toHaveCount(0);
    expect(reads).toBe(1);
  });

  test("a slate's picture that failed to load is asked for again", async ({
    page,
  }) => {
    const failing = new Set(['a'.repeat(64)]);
    const { artwork } = await open(
      page,
      [
        studio('GET /show', () => show('slate', { slate: 7, version: 2 })),
        studio('GET /slates/{slate_id}', pictured, { slate_id: 7 }),
      ],
      PAGE,
      failing,
    );
    await expect(page.locator('.bc-screen .bc-slate')).toBeVisible();
    await expect.poll(() => artwork.length).toBe(1);
    failing.clear();
    await page.clock.runFor(9_000);
    await expect(
      page.locator('.bc-screen .bc-slate [data-block="logo"] img'),
    ).toBeVisible();
  });

  test('a scene this screen does not know keeps the one on air', async ({
    page,
  }) => {
    let scene = 'board';
    await open(page, [
      studio('GET /show', () => show(scene, {}, scene === 'board' ? 1 : 2)),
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
      studio('GET /show', () => ({ ...show('board'), held: true })),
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

  test('a held rotating split stays on its teams while the clock runs, and turns again once released', async ({
    page,
  }) => {
    let held = false;
    await open(
      page,
      [
        studio('GET /show', () => ({ ...show('split', { rotate: 4 }), held })),
        ['GET', at(`${FEED}/board`), () => board(false)],
      ],
      PAGE,
      new Set(),
      {},
      true,
    );
    const teams = () =>
      page
        .locator('.bc-screen .split .slot')
        .evaluateAll((els) =>
          els.map((el) => (el as HTMLElement).dataset.team),
        );
    const clock = page.locator('.bc-screen .bar .clock').first();
    await expect(page.locator('.bc-screen .split .slot')).toHaveCount(4);
    held = true;
    await page.clock.runFor(2_000);
    const before = await teams();
    const time = await clock.textContent();
    // Server time follows the page's clock: two turns of the split go by.
    await page.clock.setFixedTime(NOW + 45_000);
    await page.clock.runFor(2_000);
    expect(await teams()).toEqual(before);
    await expect(clock).not.toHaveText(time!);
    held = false;
    await page.clock.runFor(2_000);
    await expect.poll(teams).not.toEqual(before);
  });

  test('an overlay whose key is revoked goes blank and asks for nothing more; one the server fails keeps its frame', async ({
    page,
  }) => {
    let answer: ErrorReply | null = null;
    await open(page, [
      studio('GET /show', () => answer ?? show('board')),
      ['GET', at(`${FEED}/board`), () => answer ?? board(false)],
    ]);
    const screen = page.locator('.bc-screen');
    await expect(screen.locator('.board')).toBeVisible();
    // A refusal that is not of the key itself keeps the last frame.
    for (const reply of [
      new ErrorReply(503, { code: 'DATABASE_UNAVAILABLE', message: '' }),
      new ErrorReply(401, { code: 'TOKEN_INVALID', message: '' }),
    ]) {
      answer = reply;
      await page.clock.runFor(5_000);
      await expect(screen.locator('.board')).toBeVisible();
    }
    answer = new ErrorReply(401, {
      code: 'BROADCAST_KEY_INVALID',
      message: '',
    });
    await page.clock.runFor(3_000);
    await expect(screen).toBeEmpty();
    let asked = 0;
    page.on('request', (request) => {
      if (request.headers()['x-broadcast-key']) asked += 1;
    });
    await page.clock.runFor(60_000);
    expect(asked).toBe(0);
    await expect(screen).toBeEmpty();
  });

  test('a feed that keeps failing and a crash each reach Operations once, without the key, and never show on air', async ({
    page,
  }) => {
    let down = false;
    const { leaked } = await open(page, [
      [
        'GET',
        at(`${FEED}/board`),
        () =>
          down ? new ErrorReply(503, { code: 'X', message: '' }) : board(false),
      ],
    ]);
    await expect(page.locator('.bc-screen .board')).toBeVisible();
    const reports: Record<string, unknown>[] = [];
    page.on('request', (request) => {
      if (request.url().endsWith('/broadcast/issues'))
        reports.push(request.postDataJSON());
    });

    down = true;
    // Long past the 10 s a failing feed needs, with reads failing all along.
    for (let i = 0; i < 12; i += 1) await page.clock.runFor(3_000);
    await expect.poll(() => reports.length).toBe(1);
    expect(reports[0]).toMatchObject({
      source: 'program',
      condition: 'feed',
    });
    expect(String(reports[0]!.summary)).toContain('board 503');

    // A crash names the page's address, fragment and all; the report does not.
    await page.evaluate(() => {
      const error = new Error(`boom at ${location.href}`);
      window.dispatchEvent(
        new ErrorEvent('error', { message: error.message, error }),
      );
    });
    await page.clock.runFor(3_500);
    await expect.poll(() => reports.length).toBe(2);
    expect(reports[1]).toMatchObject({ condition: 'crash' });
    expect(String(reports[1]!.summary)).toContain('boom at');
    expect(leaked).toEqual([]);
    // The frame holds what it drew: nothing of the report is on air.
    await expect(page.locator('.bc-screen .board')).toBeVisible();
    await expect(page.locator('.bc-screen')).not.toContainText('boom');
  });

  test('an overlay that cannot reach the team feeds relay says so in its heartbeat and to Operations, until it can', async ({
    page,
  }) => {
    let reachable = false;
    await page.route(`${RELAY}/**`, (route) =>
      reachable ? route.fulfill({ status: 404 }) : route.abort(),
    );
    const reports: Record<string, unknown>[] = [];
    page.on('request', (request) => {
      if (request.url().endsWith('/broadcast/issues'))
        reports.push(request.postDataJSON());
    });
    const degraded = (value: boolean) =>
      page.waitForRequest(
        (request) =>
          request.url().endsWith('/broadcast/heartbeat') &&
          request.postDataJSON().degraded === value,
      );
    const cut = degraded(true);
    await open(page, [
      studio('GET /feeds', () =>
        feeds({ relay_url: RELAY, tokens_enforced: true }),
      ),
    ]);
    await expect(page.locator('.bc-screen .board')).toBeVisible();
    await page.clock.runFor(3_500);
    expect((await cut).postDataJSON()).toMatchObject({
      kind: 'overlay',
      degraded: true,
    });
    await page.clock.runFor(3_500);
    await expect.poll(() => reports.length).toBe(1);
    expect(reports[0]).toMatchObject({ source: 'program', condition: 'relay' });

    reachable = true;
    const back = degraded(false);
    for (let i = 0; i < 5; i += 1) await page.clock.runFor(3_000);
    await back;
    // Nothing of it ever shows on air.
    await expect(page.locator('.bc-screen')).not.toContainText('relay');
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
        studio(
          'GET /show',
          () =>
            new ErrorReply(403, {
              code: 'BROADCAST_KEY_REJECTED',
              message: '',
            }),
        ),
      ],
      `${PAGE}&check`,
    );
    await expect(page.locator('.bc-screen .check')).toContainText(
      'Refused: revoked, or a key of another contest',
    );
  });

  test('long names, a long notice and 26 problems stay inside the frame', async ({
    page,
  }) => {
    const notice =
      '各位选手请注意：由于网络波动，第三机房的提交将延后评测，请勿重复提交，比赛时间将相应延长十五分钟，具体以裁判组公告为准';
    let shot = show('stats', { notice });
    await open(page, [
      studio('GET /show', () => shot),
      ['GET', at(`${FEED}/board`), () => board(false, { extreme: true })],
      ['GET', at(`${FEED}/runs`), () => runs(false)],
    ]);
    const screen = page.locator('.bc-screen');
    const bar = await screen.locator('.bar').boundingBox();
    // Every problem's row, above the bar.
    await expect(screen.locator('.stats .row')).toHaveCount(26);
    const stats = await screen.locator('.stats').boundingBox();
    expect(stats!.y + stats!.height).toBeLessThanOrEqual(bar!.y);
    // A notice longer than the bar scrolls rather than being cut.
    await expect(screen.locator('.bar .fade.in .news .line')).toHaveClass(
      /moving/,
    );

    shot = show('paused', {
      reason:
        '由于第三机房断电，比赛暂停，恢复时间请关注裁判组的后续公告以及现场广播通知',
      note: 'We will resume as soon as power is restored to every lab',
    });
    await page.reload();
    const card = screen.locator('.fs');
    await expect(card.locator('.kicker')).toBeVisible();
    // The glyph keeps to its column: the words beside it show.
    const glyph = await card.locator('.letter').boundingBox();
    expect(glyph!.width).toBeLessThanOrEqual(200);
  });

  test('the ceremony shows only what the presenter revealed', async ({
    page,
  }) => {
    const frozen = ceremony({ placed: 20 });
    // The presenter is about to open a team's held cell.
    const at_ = frozen.rows.findIndex(
      (row, i) =>
        i < frozen.rows.length - 20 &&
        row.cells.some((cell) => cell.status === 'pending'),
    );
    const team = frozen.rows[at_]!;
    const problem = team.cells.findIndex((cell) => cell.status === 'pending');
    const feed = ceremony({
      placed: 20,
      focus: { user_id: team.user_id, moment: 'armed', problem },
    });
    await open(page, [
      studio('GET /show', () => show('ceremony')),
      ['GET', at(`${FEED}/ceremony`), () => feed],
    ]);
    const frame = page.locator('.bc-screen[data-scene="ceremony"]');
    await expect(frame).toBeVisible();
    // The cell about to open is outlined, still held; the stage names the
    // problem and nothing of its result.
    const armed = frame.locator('.cell.armed');
    await expect(armed).toHaveCount(1);
    await expect(armed).toHaveClass(/wait/);
    const label = feed.problems[problem]!.label;
    await expect(frame.locator('.stage')).toContainText(
      `Problem ${label} opens`,
    );
    await expect(frame.locator('.stage')).toContainText(team.display_name);
    // A team whose place is not final shows no rank, only where it stands
    // so far, muted.
    const rank = frame.locator('.row.featured .rank');
    await expect(rank).toHaveText(String(team.position));
    await expect(rank).toHaveClass(/\bso-far\b/);
  });

  test('an award fills the frame in its tier, named in the viewer’s language', async ({
    page,
  }) => {
    const feed = ceremony({ placed: 200 });
    const winner = {
      ...feed.rows[0]!,
      award: {
        id: 'first',
        tier: 1,
        label_key: 'studio.console.scenes.ceremony',
      },
    };
    await open(page, [
      studio('GET /show', () => show('ceremony')),
      [
        'GET',
        at(`${FEED}/ceremony`),
        () => ({
          ...feed,
          rows: [winner, ...feed.rows.slice(1)],
          focus: { user_id: winner.user_id, moment: 'awarded' },
        }),
      ],
    ]);
    const card = page.locator('.fs.award');
    await expect(card).toHaveAttribute('data-tier', 'gold');
    await expect(card.locator('.letter')).toHaveText('1');
    await expect(card.locator('.kicker')).toHaveText('Ceremony');
    await expect(card.locator('.head')).toHaveText(winner.display_name);
  });

  test('before the presenter starts, the ceremony scene keeps the desk up', async ({
    page,
  }) => {
    await open(page, [studio('GET /show', () => show('ceremony'))]);
    const frame = page.locator('.bc-screen[data-scene="ceremony"]');
    await expect(frame.locator('.board')).toBeVisible();
    await expect(frame.locator('.stage')).toHaveCount(0);
  });

  test('a ceremony the plugin could not serve is asked for again, slowly', async ({
    page,
  }) => {
    const team = board(true).rows[0]!;
    let up = false;
    let asked = 0;
    await open(page, [
      studio('GET /show', () => show('ceremony')),
      [
        'GET',
        at(`${FEED}/ceremony`),
        () => {
          asked += 1;
          return up
            ? ceremony({
                focus: {
                  user_id: team.user_id,
                  moment: 'armed',
                  problem: 0,
                },
              })
            : new ErrorReply(404, { code: 'NOT_FOUND', message: '' });
        },
      ],
    ]);
    const frame = page.locator('.bc-screen[data-scene="ceremony"]');
    await expect(frame.locator('.board')).toBeVisible();
    await expect.poll(() => asked).toBeGreaterThan(0);
    const before = asked;
    await page.clock.runFor(30_000);
    expect(asked - before).toBeLessThanOrEqual(1);
    up = true;
    await page.clock.runFor(65_000);
    await expect(frame.locator('.stage')).toHaveCount(1);
  });
});

/** What a board's rows did, frame by frame, from its next move until
    every row has landed. */
interface Watched {
  /** The window's top and bottom on screen. */
  view: { top: number; bottom: number };
  frames: {
    /** Each row's top on screen, by team. */
    tops: Record<string, number>;
    /** Each row's top on the board's sheet, which the window runs over. */
    onSheet: Record<string, number>;
    flying: string | null;
    /** Every row lifted over the others, by team. */
    lifted: string[];
    passing: string | null;
  }[];
}

/**
 * Records the board's rows frame by frame through its next move, on a
 * clock of its own: once the move starts, every move on the board is held
 * and stepped a sixtieth of a second at a time, and each step is recorded
 * once the page has drawn it. So the record is the same however busy the
 * machine is: the board as it shows at 60 frames a second.
 */
function watchBoard(page: Page): Promise<Watched> {
  return page.evaluate(async () => {
    const STEP = 1000 / 60;
    const ours = (a: Animation) =>
      !(a instanceof CSSTransition) && !(a instanceof CSSAnimation);
    const board = () =>
      Array.from(document.querySelectorAll('.board .row, .board .sheet'));
    const moves = () =>
      board().flatMap((el) => el.getAnimations().filter(ours));
    const drawn = () =>
      new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(r)));
    const rect = document
      .querySelector('.board .rows')!
      .getBoundingClientRect();
    const watched: Watched = {
      view: { top: rect.top, bottom: rect.bottom },
      frames: [],
    };
    const begun = performance.now();
    while (moves().length === 0) {
      if (performance.now() - begun > 6000) return watched;
      await new Promise((r) => requestAnimationFrame(r));
    }
    const record = () => {
      const sheetTop = document
        .querySelector('.board .sheet')!
        .getBoundingClientRect().top;
      const frame: Watched['frames'][number] = {
        tops: {},
        onSheet: {},
        flying: null,
        lifted: [],
        passing: null,
      };
      for (const row of Array.from(
        document.querySelectorAll<HTMLElement>('.board .row'),
      )) {
        const name = row.querySelector('.team')!.textContent!;
        const top = row.getBoundingClientRect().top;
        frame.tops[name] = top;
        frame.onSheet[name] = top - sheetTop;
        // Lifted: flying, riding over others, or landing, still off the
        // board until it has dropped.
        if (
          row.matches('.flying, .lifted') ||
          parseFloat(getComputedStyle(row).top) < 0
        )
          frame.lifted.push(name);
        if (row.classList.contains('flying')) {
          frame.flying = name;
          frame.passing =
            row.querySelector<HTMLElement>('.rank')!.dataset.passing ?? null;
        }
      }
      watched.frames.push(frame);
    };
    moves().forEach((a) => a.pause());
    await drawn();
    record();
    // Until the board lands: a row the flier reaches starts its step a
    // frame after, so the board is asked, not only the moves.
    const flying = () => document.querySelector('.board .row.flying') !== null;
    for (let k = 0; k < 600; k++) {
      // Moves begun since the last step are held by the board itself, at
      // the time it is held at.
      for (const a of moves()) {
        if (a.playState === 'running') a.pause();
      }
      const live = moves().filter((a) => {
        const end = a.effect?.getComputedTiming().endTime;
        return Number(a.currentTime ?? 0) < Number(end ?? 0);
      });
      if (live.length === 0 && !flying()) break;
      for (const a of live) {
        // A move held at its end is paused, not finished: one that reaches
        // its end is let finish, as it would at its own pace.
        const end = Number(a.effect?.getComputedTiming().endTime ?? 0);
        const next = Number(a.currentTime ?? 0) + STEP;
        // Within a millisecond of its end it is let finish: sixtieths add
        // up a hair short of a whole duration, and a move held that close
        // to its end no longer counts as running, so it would never end.
        if (next >= end - 1) a.finish();
        else a.currentTime = next;
      }
      await drawn();
      record();
    }
    return watched;
  });
}

/** Waits for the board to land and its rows to set down. */
async function landed(page: Page) {
  await expect(page.locator('.board .row.flying')).toHaveCount(0);
  await page
    .locator('.board')
    .evaluate((el) =>
      Promise.all(
        el.getAnimations({ subtree: true }).map((a) => a.finished),
      ).then(() => {}),
    );
}

/** Expects `row` to come to rest `place` places down the window. */
async function expectAt(
  page: Page,
  row: ReturnType<Page['locator']>,
  place: number,
) {
  await expect
    .poll(async () => {
      const top = (await page.locator('.board .rows').boundingBox())!.y;
      return Math.round((await row.boundingBox())!.y - top);
    })
    .toBe(place * ROW);
}

/**
 * The rule the board keeps: no row jumps. A row comes into the page and
 * leaves it only out of view; on the sheet the window runs over, no row
 * but a flier crossing the board moves half a place in a frame; and the
 * window never shows more than two empty places (the place a flier has
 * just left, and one a passed row is stepping into).
 */
function expectNoJumps(watched: Watched) {
  const { view, frames } = watched;
  expect(frames.length).toBeGreaterThan(10);
  const inView = (top: number) => top > view.top - ROW && top < view.bottom;
  for (let k = 1; k < frames.length; k++) {
    const before = frames[k - 1]!.tops;
    const now = frames[k]!.tops;
    const flier = frames[k]!.flying;
    for (const [name, top] of Object.entries(now)) {
      const was = before[name];
      if (was === undefined) {
        expect(inView(top), `${name} came into the page in view`).toBe(false);
      } else if (name !== flier && (inView(top) || inView(was))) {
        const moved = frames[k]!.onSheet[name]! - frames[k - 1]!.onSheet[name]!;
        expect(Math.abs(moved), `${name} jumped`).toBeLessThan(ROW / 2);
      }
    }
    for (const [name, was] of Object.entries(before)) {
      if (now[name] === undefined) {
        expect(inView(was), `${name} left the page in view`).toBe(false);
      }
    }
    const tops = Object.values(now);
    const empty = Array.from(
      { length: Math.round((view.bottom - view.top) / ROW) },
      (_, i) => view.top + i * ROW + ROW / 2,
    ).filter((mid) => !tops.some((top) => top <= mid && mid < top + ROW));
    expect(empty.length, 'empty places in view').toBeLessThanOrEqual(2);
  }
}

const ROW = 64;

/** The board scene on page one, live, with its feed `rows` can change. */
async function openBoard(page: Page, rows: () => unknown[], params = {}) {
  const live = board(false);
  await open(page, [
    studio('GET /show', () => show('board', params)),
    ['GET', at(`${FEED}/board`), () => ({ ...live, rows: rows() })],
  ]);
  await expect(page.locator('.board .row').first()).toBeVisible();
  await settled(page);
}

test.describe('on-air motion', () => {
  /** Holds every animation on air halfway, and reads each face's opacity. */
  // Every animation from here on holds at its start, so a change lasting
  // less than a read's interval is still there to read.
  const hold = async (page: Page) => {
    const cdp = await page.context().newCDPSession(page);
    await cdp.send('Animation.enable');
    await cdp.send('Animation.setPlaybackRate', { playbackRate: 0 });
    return cdp;
  };

  const halfway = (page: Page, selector: string) =>
    page.locator('.bc-screen').evaluate(async (screen, faces) => {
      for (const a of screen.getAnimations({ subtree: true })) {
        a.pause();
        const end = Number(a.effect?.getComputedTiming().endTime ?? 0);
        if (Number.isFinite(end)) a.currentTime = end / 2;
      }
      await new Promise((r) =>
        requestAnimationFrame(() => requestAnimationFrame(r)),
      );
      return Array.from(screen.querySelectorAll(faces)).map((el) => ({
        out: el.classList.contains('out'),
        opacity: Number(getComputedStyle(el).opacity),
      }));
    }, selector);

  test('a cut plays the scene on air out as the next plays in, never a frame of neither', async ({
    page,
  }) => {
    const live = board(false);
    let shot = show('board');
    await open(page, [
      studio('GET /show', () => shot),
      ['GET', at(`${FEED}/board`), () => live],
    ]);
    await expect(page.locator('.bc-screen .board')).toBeVisible();
    await settled(page);
    const cdp = await hold(page);
    shot = show('stats', {});
    await expect(page.locator('.bc-screen .scene.out')).toHaveCount(1);
    const faces = await halfway(page, '.bc-screen > .scene');
    expect(faces).toHaveLength(2);
    for (const face of faces) {
      expect(face.opacity).toBeGreaterThan(0.05);
      expect(face.opacity).toBeLessThan(0.95);
    }
    await cdp.send('Animation.setPlaybackRate', { playbackRate: 1 });
    await page.locator('.bc-screen').evaluate((screen) => {
      for (const a of screen.getAnimations({ subtree: true })) a.play();
    });
    await settled(page);
    await expect(page.locator('.bc-screen .scene')).toHaveCount(1);
    await expect(page.locator('.bc-screen .scene.in .stats')).toBeVisible();
  });

  test('a scene coming on air dissolves in whole: none of its figures plays its own way in', async ({
    page,
  }) => {
    const live = board(false);
    let shot = show('stats', {});
    await open(page, [
      studio('GET /show', () => shot),
      ['GET', at(`${FEED}/board`), () => live],
    ]);
    await expect(page.locator('.bc-screen .scene.in .stats')).toBeVisible();
    await settled(page);
    await hold(page);
    shot = show('board');
    await expect(page.locator('.bc-screen .scene.in .board')).toBeVisible();
    await expect(
      page.locator('.bc-screen .scene.in .board .row').first(),
    ).toBeVisible();
    // Only the scene coming in: the one going out may still be showing a
    // figure change of its own.
    const playing = await page
      .locator('.bc-screen .scene.in')
      .evaluate((scene) => {
        const names = scene
          .getAnimations({ subtree: true })
          .map((a) => (a as CSSAnimation).animationName);
        return {
          faces: names.filter((n) => n === 'bc-swap-in').length,
          scene: names.filter((n) => n === 'bc-fade-in').length,
        };
      });
    expect(playing.faces).toBe(0);
    expect(playing.scene).toBeGreaterThan(0);
  });

  test('a board whose rows arrive while its scene is still coming in brings them in with the scene', async ({
    page,
  }) => {
    const live = board(false);
    let ready = false;
    // Held from the first frame: the scene stays on its way in.
    await hold(page);
    await open(page, [
      studio('GET /show', () => show('board')),
      ['GET', at(`${FEED}/board`), () => (ready ? live : null)],
    ]);
    await expect(page.locator('.bc-screen .scene.in')).toHaveCount(1);
    ready = true;
    await page.clock.runFor(5_000);
    await expect(
      page.locator('.bc-screen .scene.in .board .row').first(),
    ).toBeAttached();
    const playing = await page
      .locator('.bc-screen .scene.in')
      .evaluate((scene) => {
        const names = scene
          .getAnimations({ subtree: true })
          .map((a) => (a as CSSAnimation).animationName);
        return {
          faces: names.filter((n) => n === 'bc-swap-in').length,
          scene: names.filter((n) => n === 'bc-fade-in').length,
        };
      });
    expect(playing.scene).toBe(1);
    expect(playing.faces).toBe(0);
  });

  test('a figure that changes while its scene is part way in plays its change, not a cut', async ({
    page,
  }) => {
    const live = board(false);
    let rows = live.rows;
    let shot = show('stats', {});
    await open(page, [
      studio('GET /show', () => shot),
      ['GET', at(`${FEED}/board`), () => ({ ...live, rows })],
    ]);
    await expect(page.locator('.bc-screen .scene.in .stats')).toBeVisible();
    await settled(page);
    await hold(page);
    shot = show('board');
    const penalty = page
      .locator('.bc-screen .scene.in .board .row')
      .first()
      .locator('.pen');
    await expect(penalty).toHaveText(String(rows[0]!.penalty_minutes));
    // The scene shows, part drawn, when the figure changes.
    await page.locator('.bc-screen .scene.in').evaluate((scene) => {
      for (const a of scene.getAnimations()) {
        a.pause();
        const end = Number(a.effect?.getComputedTiming().endTime ?? 0);
        a.currentTime = end * 0.4;
      }
    });
    rows = rows.map((row, i) =>
      i === 0
        ? { ...row, penalty_minutes: (row.penalty_minutes ?? 0) + 20 }
        : row,
    );
    await expect(penalty.locator('.face.out')).toHaveCount(1);
    await expect(penalty.locator('.face.in')).not.toHaveClass(/first/);
  });

  test("the freeze shade on a team's timeline grows in, never in one frame", async ({
    page,
  }) => {
    const latest = runs(true);
    const team = latest.runs[2]!.user_id;
    const history = {
      held_back: false,
      runs: latest.runs.filter((run) => run.user_id === team),
    };
    let holds: number | undefined = undefined;
    await open(page, [
      studio('GET /show', () => show('team', { team })),
      [
        'GET',
        at(`${FEED}/board`),
        () => ({ ...board(false), holds_from_seconds: holds }),
      ],
      [
        'GET',
        at(`${FEED}/runs`),
        (url) => (url.searchParams.has('user_id') ? history : latest),
      ],
    ]);
    const track = page.locator('.bc-screen .tc .timeline .track');
    await expect(track.locator('.mark').first()).toBeVisible();
    await settled(page);
    await hold(page);
    holds = 120 * 60;
    await expect
      .poll(() =>
        track.evaluate(
          (el) => el.querySelector('.freeze')?.getAnimations().length ?? 0,
        ),
      )
      .toBeGreaterThan(0);
  });

  test('a row that stops or starts being featured fades its highlight and edge, never in one frame', async ({
    page,
  }) => {
    const live = board(false);
    let around = live.rows[0]!.user_id;
    await open(page, [
      studio('GET /show', () => show('board', { around }, around)),
      ['GET', at(`${FEED}/board`), () => live],
    ]);
    await expect(page.locator('.board .row.featured')).toBeVisible();
    await settled(page);
    await hold(page);
    around = live.rows[1]!.user_id;
    const fading = (name: string) =>
      page
        .locator('.bc-screen .board .row', { hasText: name })
        .evaluate((row) =>
          row
            .getAnimations({ subtree: true })
            .map(
              (a) =>
                `${(a.effect as KeyframeEffect).pseudoElement ?? ''}${(a as CSSTransition).transitionProperty}`,
            )
            .sort(),
        );
    await expect
      .poll(() => fading(live.rows[1]!.display_name))
      .toEqual(['::beforeopacity', 'background-color']);
    expect(await fading(live.rows[0]!.display_name)).toEqual([
      '::beforeopacity',
      'background-color',
    ]);
  });

  test("a team's timeline opens when its first run lands, never in one frame", async ({
    page,
  }) => {
    const latest = runs(true);
    const team = latest.runs[2]!.user_id;
    let history = { held_back: false, runs: [] as typeof latest.runs };
    await open(page, [
      studio('GET /show', () => show('team', { team })),
      ['GET', at(`${FEED}/board`), () => board(false)],
      [
        'GET',
        at(`${FEED}/runs`),
        (url) => (url.searchParams.has('user_id') ? history : latest),
      ],
    ]);
    const card = page.locator('.bc-screen .tc');
    await expect(card.locator('.problems')).toBeVisible();
    await expect(card.locator('.runs .item')).toHaveCount(0);
    await settled(page);
    await hold(page);
    history = {
      held_back: false,
      runs: latest.runs.filter((run) => run.user_id === team),
    };
    await expect(card.getByTestId('timeline')).toHaveCount(1);
    // Held at its start, the timeline has yet to take any room or show.
    const shown = await card.getByTestId('timeline').evaluate((el) => {
      const open = el.closest('.reveal')!;
      return {
        height: open.getBoundingClientRect().height,
        opacity: Number(getComputedStyle(open).opacity),
      };
    });
    expect(shown.height).toBeLessThan(1);
    expect(shown.opacity).toBeLessThan(0.05);
  });

  test("a team's latest runs open when its first run lands, never in one frame", async ({
    page,
  }) => {
    const latest = runs(true);
    const team = latest.runs[2]!.user_id;
    let history = { held_back: false, runs: [] as typeof latest.runs };
    await open(page, [
      studio('GET /show', () => show('team', { team })),
      ['GET', at(`${FEED}/board`), () => board(false)],
      [
        'GET',
        at(`${FEED}/runs`),
        (url) => (url.searchParams.has('user_id') ? history : latest),
      ],
    ]);
    const card = page.locator('.bc-screen .tc');
    await expect(card.locator('.problems')).toBeVisible();
    await expect(card.locator('.runs .item')).toHaveCount(0);
    await settled(page);
    await hold(page);
    history = {
      held_back: false,
      runs: latest.runs.filter((run) => run.user_id === team),
    };
    await expect(card.locator('.runs .item').first()).toBeAttached();
    // Held at its start, the list has yet to take any room or show.
    const shown = await card.locator('.runs').evaluate((el) => {
      const open = el.closest('.reveal') ?? el;
      return {
        height: open.getBoundingClientRect().height,
        opacity: Number(getComputedStyle(open).opacity),
      };
    });
    expect(shown.height).toBeLessThan(1);
    expect(shown.opacity).toBeLessThan(0.05);
  });

  test('rows a page turn brings in come with their figures drawn, none playing its own way in', async ({
    page,
  }) => {
    const live = board(false);
    let shot = show('board', { page: 0 });
    await open(page, [
      studio('GET /show', () => shot),
      ['GET', at(`${FEED}/board`), () => live],
    ]);
    await expect(page.locator('.bc-screen .board .row').first()).toBeVisible();
    await settled(page);
    await hold(page);
    shot = show('board', { page: 1 }, 2);
    await expect(
      page.locator('.bc-screen .board .row', {
        hasText: live.rows[20]!.display_name,
      }),
    ).toBeAttached();
    const playing = await page
      .locator('.bc-screen .board')
      .evaluate(
        (board) =>
          board
            .getAnimations({ subtree: true })
            .filter((a) => (a as CSSAnimation).animationName === 'bc-swap-in')
            .length,
      );
    expect(playing).toBe(0);
  });

  test('a figure on the board changes over a dissolve, the old and new number both drawn on the way', async ({
    page,
  }) => {
    const live = board(false);
    let rows = live.rows;
    await open(page, [
      studio('GET /show', () => show('board')),
      ['GET', at(`${FEED}/board`), () => ({ ...live, rows })],
    ]);
    const penalty = page
      .locator('.bc-screen .board .row')
      .first()
      .locator('.pen');
    await expect(penalty).toHaveText(String(rows[0]!.penalty_minutes));
    await settled(page);
    await hold(page);
    rows = rows.map((row, i) =>
      i === 0
        ? { ...row, penalty_minutes: (row.penalty_minutes ?? 0) + 20 }
        : row,
    );
    await expect(penalty.locator('.face.out')).toHaveCount(1);
    const faces = await halfway(page, '.board .row:first-child .pen .face');
    expect(faces.map((face) => face.out)).toEqual([true, false]);
    for (const face of faces) {
      expect(face.opacity).toBeGreaterThan(0.05);
      expect(face.opacity).toBeLessThan(0.95);
    }
  });

  test('a figure that changes again while it is still coming in leaves from where it shows', async ({
    page,
  }) => {
    const live = board(false);
    let rows = live.rows;
    await open(page, [
      studio('GET /show', () => show('board')),
      ['GET', at(`${FEED}/board`), () => ({ ...live, rows })],
    ]);
    const penalty = page
      .locator('.bc-screen .board .row')
      .first()
      .locator('.pen');
    await expect(penalty).toHaveText(String(rows[0]!.penalty_minutes));
    await settled(page);
    await hold(page);
    const bump = (by: number) =>
      (rows = rows.map((row, i) =>
        i === 0
          ? { ...row, penalty_minutes: (row.penalty_minutes ?? 0) + by }
          : row,
      ));
    bump(20);
    await expect(penalty.locator('.face.out')).toHaveCount(1);
    // Halfway in, the rest of the frame left as it is.
    const was = await penalty.locator('.face.in').evaluate(async (el) => {
      for (const a of el.getAnimations()) {
        a.currentTime = Number(a.effect?.getComputedTiming().endTime) / 2;
      }
      await new Promise((r) =>
        requestAnimationFrame(() => requestAnimationFrame(r)),
      );
      return Number(getComputedStyle(el).opacity);
    });
    expect(was).toBeGreaterThan(0.05);
    expect(was).toBeLessThan(0.95);
    // Changed again halfway in: the half-drawn number starts its way out
    // as it shows, not drawn whole for a frame.
    bump(20);
    const leaving = penalty.locator('.face.out', {
      hasText: String(live.rows[0]!.penalty_minutes! + 20),
    });
    await expect(leaving).toHaveCount(1);
    const opacity = await leaving.evaluate((el) =>
      Number(getComputedStyle(el).opacity),
    );
    expect(Math.abs(opacity - was)).toBeLessThan(0.05);
  });

  test('a cell whose result is taken back empties over a dissolve, its sign leaving with it', async ({
    page,
  }) => {
    const live = board(false);
    let rows = live.rows;
    await open(page, [
      studio('GET /show', () => show('board')),
      ['GET', at(`${FEED}/board`), () => ({ ...live, rows })],
    ]);
    const row = page.locator('.bc-screen .board .row').first();
    const j = rows[0]!.cells.findIndex((cell) => cell.status === 'solved');
    const cell = row.locator(`:is(.cell, .gap):nth-child(${5 + j})`);
    await expect(cell.locator('.face.in')).toHaveCount(1);
    await settled(page);
    await hold(page);
    rows = rows.map((r, i) =>
      i === 0
        ? {
            ...r,
            cells: r.cells.map((c, k) =>
              k === j ? { status: 'untried' as const } : c,
            ),
          }
        : r,
    );
    await expect(cell).toHaveClass(/gap/);
    await expect(cell.locator('.face.out')).toHaveCount(1);
    await expect(cell.locator('.face.out')).toHaveCSS('opacity', '1');
  });

  test('a solve lights its cell through every render until the light ends, then never again', async ({
    page,
  }) => {
    const live = board(false);
    let rows = live.rows;
    await open(page, [
      studio('GET /show', () => show('board')),
      ['GET', at(`${FEED}/board`), () => ({ ...live, rows })],
    ]);
    const flash = page.locator('.bc-screen .board .cell .flash');
    await expect(page.locator('.bc-screen .board .row').first()).toBeVisible();
    await settled(page);
    await expect(flash).toHaveCount(0);
    await hold(page);
    const j = rows[2]!.cells.findIndex((cell) => cell.status !== 'solved');
    // The team solves it and climbs a place with it.
    const solver = {
      ...rows[2]!,
      cells: rows[2]!.cells.map((cell, k) =>
        k === j ? { status: 'solved' as const, solved_minute: 60 } : cell,
      ),
    };
    rows = [rows[0]!, solver, rows[1]!, ...rows.slice(3)] as typeof rows;
    await page.clock.runFor(3_000);
    await expect(flash).toHaveCount(1);
    // The page draws four times a second: the light outlives every render.
    await page.clock.runFor(2_000);
    await expect(flash).toHaveCount(1);
    await flash.evaluate((el) => el.getAnimations()[0]!.finish());
    await expect(flash).toHaveCount(0);
    await page.clock.runFor(5_000);
    await expect(flash).toHaveCount(0);
  });

  test('an untried cell that gets a result fills in from nothing, never a frame with only its outline', async ({
    page,
  }) => {
    const live = board(false);
    let rows = live.rows;
    const j = rows[0]!.cells.findIndex((cell) => cell.status === 'untried');
    expect(j).toBeGreaterThanOrEqual(0);
    await open(page, [
      studio('GET /show', () => show('board')),
      ['GET', at(`${FEED}/board`), () => ({ ...live, rows })],
    ]);
    const row = page.locator('.bc-screen .board .row').first();
    await expect(row).toBeVisible();
    await settled(page);
    // Its first frame is read with every animation held at its start.
    await hold(page);
    rows = rows.map((r, i) =>
      i === 0
        ? {
            ...r,
            cells: r.cells.map((cell, k) =>
              k === j ? { ...cell, status: 'solved' as const } : cell,
            ),
          }
        : r,
    );
    await expect(row.locator(':scope > .gap')).toHaveCount(
      live.rows[0]!.cells.filter((c) => c.status === 'untried').length - 1,
    );
    // Its first frame: the result has not started to show, and no outline
    // stands in for it.
    const first = await page
      .locator('.bc-screen')
      .evaluate(async (screen, at) => {
        const row = screen.querySelector('.board .row')!;
        const el = row.querySelectorAll(':scope > .cell, :scope > .gap')[at]!;
        return getComputedStyle(el).outlineColor;
      }, j);
    expect(first).toBe('rgba(0, 0, 0, 0)');
  });
});

test.describe('board motion', () => {
  test('a long climb asks the page about running animations a bounded number of times per row it brings in', async ({
    page,
  }) => {
    const base = ceremony({ placed: 20 });
    const team = base.rows[150]!;
    let feed: object = {
      ...base,
      focus: { user_id: team.user_id, moment: 'armed', problem: 0 },
    };
    await open(page, [
      studio('GET /show', () => show('ceremony')),
      ['GET', at(`${FEED}/ceremony`), () => feed],
    ]);
    await expect(page.locator('.row.featured')).toContainText(
      team.display_name,
    );
    await settled(page);
    // Each call reads the page's styles afresh; asked once per figure a row
    // mounts, a long climb stalls the screen for seconds.
    await page.evaluate(() => {
      const w = window as unknown as { asked: number; mounted: number };
      w.asked = 0;
      w.mounted = 0;
      const own = Element.prototype.getAnimations;
      Element.prototype.getAnimations = function (this: Element, ...args) {
        w.asked += 1;
        return own.apply(this, args);
      };
      new MutationObserver((records) => {
        for (const r of records)
          for (const n of Array.from(r.addedNodes))
            if (n instanceof Element && n.matches('.board .row'))
              w.mounted += 1;
      }).observe(document.body, { childList: true, subtree: true });
    });
    feed = {
      ...base,
      rows: climbed(base.rows, 150, 2),
      focus: { user_id: team.user_id, moment: 'revealed', problem: 0 },
    };
    await expect(page.locator('.board .row.flying')).toHaveCount(1);
    await expect(page.locator('.board .row.flying')).toHaveCount(0, {
      timeout: 20_000,
    });
    const { asked, mounted } = await page.evaluate(() => {
      const w = window as unknown as { asked: number; mounted: number };
      return { asked: w.asked, mounted: w.mounted };
    });
    expect(mounted).toBeGreaterThan(20);
    expect(asked / mounted).toBeLessThan(4);
  });

  test('figures a long climb brings in are drawn as plain faces, with nothing of a change until one comes', async ({
    page,
  }) => {
    const base = ceremony({ placed: 20 });
    const team = base.rows[150]!;
    let feed: object = {
      ...base,
      focus: { user_id: team.user_id, moment: 'armed', problem: 0 },
    };
    await open(page, [
      studio('GET /show', () => show('ceremony')),
      ['GET', at(`${FEED}/ceremony`), () => feed],
    ]);
    await expect(page.locator('.row.featured')).toContainText(
      team.display_name,
    );
    await settled(page);
    feed = {
      ...base,
      rows: climbed(base.rows, 150, 2),
      focus: { user_id: team.user_id, moment: 'revealed', problem: 0 },
    };
    await expect(page.locator('.board .row.flying')).toHaveCount(1);
    await expect(page.locator('.board .row.flying')).toHaveCount(0, {
      timeout: 20_000,
    });
    // What the page draws a figure with: its face straight inside its
    // swap, or with the parts that play a change wrapped around it. Each
    // part is work for every figure of every row the climb brings in.
    const wrapped = await page.evaluate(() => {
      const fiberOf = (el: Element) => {
        const key = Object.keys(el).find((k) => k.startsWith('__reactFiber'));
        return key
          ? (el as unknown as Record<string, { return: unknown }>)[key]
          : undefined;
      };
      const faces = Array.from(
        document.querySelectorAll('.board .row .swap > .face'),
      );
      return {
        faces: faces.length,
        // Each wrapped face: whether its figure is one that changed, the
        // place of a row the climber passed or a figure of the climber.
        wrapped: faces
          .filter((face) => {
            const parent = fiberOf(face.parentElement!);
            return fiberOf(face)?.return !== parent;
          })
          .map(
            (face) =>
              face.closest('.rank') !== null ||
              face.closest('.row.featured') !== null,
          ),
      };
    });
    expect(wrapped.faces).toBeGreaterThan(100);
    // Only the figures that changed play their change; every other figure
    // is drawn plain.
    expect(wrapped.wrapped.length).toBeGreaterThan(0);
    expect(wrapped.wrapped.every(Boolean)).toBe(true);
  });

  test('a row drawn plain shows the same pixels as after its figures changed and came back', async ({
    page,
  }) => {
    const live = board(false);
    let rows = live.rows;
    await open(page, [
      studio('GET /show', () => show('board')),
      ['GET', at(`${FEED}/board`), () => ({ ...live, rows })],
    ]);
    const row = page.locator('.bc-screen .board .row').first();
    await expect(row).toContainText(live.rows[0]!.display_name);
    await settled(page);
    // The row as drawn for good: its type loaded, and two shots alike.
    await page.evaluate(() => document.fonts.ready.then(() => {}));
    const shoot = () => row.screenshot({ animations: 'disabled' });
    let plain = await shoot();
    for (let again = await shoot(); !again.equals(plain); again = await shoot())
      plain = again;
    // Every figure of the row but its place changes, and then changes
    // back: each now plays its changes, showing the value it came with.
    const changed = live.rows.map((r, i) =>
      i === 0
        ? {
            ...r,
            penalty_minutes: (r.penalty_minutes ?? 0) + 20,
            cells: r.cells.map((cell) =>
              cell.status === 'untried'
                ? cell
                : { ...cell, rejected: (cell.rejected ?? 0) + 1 },
            ),
          }
        : r,
    );
    const penalty = String(live.rows[0]!.penalty_minutes);
    rows = changed;
    await expect(row.locator('.pen')).toHaveText(
      String(changed[0]!.penalty_minutes),
    );
    await settled(page);
    rows = live.rows;
    await expect(row.locator('.pen')).toHaveText(penalty);
    await settled(page);
    await expect(row.locator('.face.out')).toHaveCount(0);
    expect(await row.locator('.face:not(.first)').count()).toBeGreaterThan(5);
    // Nothing holds a face that came in: an animation held at its end draws
    // the face on a path of its own, its type shaded unlike a plain one.
    expect(
      await row.evaluate((el) => el.getAnimations({ subtree: true }).length),
    ).toBe(0);
    const swapped = await row.screenshot({ animations: 'disabled' });
    if (!swapped.equals(plain)) {
      // Where the two differ, and what is drawn there, to say why.
      const diff = await page.evaluate(
        async ([a, b]) => {
          const load = async (src: string) => {
            const img = await createImageBitmap(
              await (await fetch(`data:image/png;base64,${src}`)).blob(),
            );
            const canvas = new OffscreenCanvas(img.width, img.height);
            const ctx = canvas.getContext('2d')!;
            ctx.drawImage(img, 0, 0);
            return ctx.getImageData(0, 0, img.width, img.height);
          };
          const [x, y] = await Promise.all([load(a), load(b)]);
          let count = 0;
          let worst = 0;
          const box = [Infinity, Infinity, -1, -1];
          for (let i = 0; i < x.data.length; i += 4) {
            const d = Math.max(
              ...[0, 1, 2, 3].map((k) =>
                Math.abs(x.data[i + k]! - y.data[i + k]!),
              ),
            );
            if (d === 0) continue;
            count += 1;
            worst = Math.max(worst, d);
            const p = i / 4;
            const px = p % x.width;
            const py = Math.floor(p / x.width);
            box[0] = Math.min(box[0]!, px);
            box[1] = Math.min(box[1]!, py);
            box[2] = Math.max(box[2]!, px);
            box[3] = Math.max(box[3]!, py);
          }
          return {
            size: [x.width, x.height, y.width, y.height],
            count,
            worst,
            box,
          };
        },
        [plain.toString('base64'), swapped.toString('base64')],
      );
      const html = await row.evaluate((el) => el.outerHTML);
      console.log(`plain row ${plain.toString('base64')}`);
      console.log(`swapped row ${swapped.toString('base64')}`);
      expect(swapped.equals(plain), `${JSON.stringify(diff)} ${html}`).toBe(
        true,
      );
    }
  });

  test('a long climb compares each board read with the last once, not at every frame it draws', async ({
    page,
  }) => {
    const base = ceremony({ placed: 20 });
    const team = base.rows[150]!;
    let feed: object = {
      ...base,
      focus: { user_id: team.user_id, moment: 'armed', problem: 0 },
    };
    await open(page, [
      studio('GET /show', () => show('ceremony')),
      ['GET', at(`${FEED}/ceremony`), () => feed],
    ]);
    await expect(page.locator('.row.featured')).toContainText(
      team.display_name,
    );
    await settled(page);
    // Comparing a read with the last writes out every row; the travelling
    // window draws the board dozens of times a climb.
    await page.evaluate(() => {
      const w = window as unknown as { written: number; reads: number };
      w.written = 0;
      w.reads = 0;
      const write = JSON.stringify;
      JSON.stringify = ((...args: Parameters<typeof write>) => {
        w.written += 1;
        return write(...args);
      }) as typeof write;
      const fetch = window.fetch;
      window.fetch = (...args) => {
        if (String(args[0]).includes('/ceremony')) w.reads += 1;
        return fetch(...args);
      };
    });
    feed = {
      ...base,
      rows: climbed(base.rows, 150, 2),
      focus: { user_id: team.user_id, moment: 'revealed', problem: 0 },
    };
    await expect(page.locator('.board .row.flying')).toHaveCount(1);
    await expect(page.locator('.board .row.flying')).toHaveCount(0, {
      timeout: 20_000,
    });
    const { written, reads } = await page.evaluate(() => {
      const w = window as unknown as { written: number; reads: number };
      return { written: w.written, reads: w.reads };
    });
    expect(reads).toBeGreaterThan(0);
    // Each read: its own rows, once each (the rows it is compared with
    // were written out when they were read), and the little else the
    // screen writes out.
    expect(written / reads).toBeLessThan(2 * base.rows.length);
  });

  test('a team that climbs hovers lifted at its place, then drops onto the board', async ({
    page,
  }) => {
    const base = ceremony({ placed: 20 });
    const team = base.rows[40]!;
    let feed: object = {
      ...base,
      focus: { user_id: team.user_id, moment: 'armed', problem: 0 },
    };
    await open(page, [
      studio('GET /show', () => show('ceremony')),
      ['GET', at(`${FEED}/ceremony`), () => feed],
    ]);
    const row = page.locator('.board .row.featured');
    await expect(row).toContainText(team.display_name);
    await settled(page);
    feed = {
      ...base,
      rows: climbed(base.rows, 40, 10),
      focus: { user_id: team.user_id, moment: 'revealed', problem: 0 },
    };
    await expect(row).toHaveClass(/flying/);
    await expect(row).toHaveClass(/landing/, { timeout: 15_000 });
    // As it lands: still lifted, its fall waiting out the hover.
    const fall = await row.evaluate((el) => {
      const shadow = el
        .getAnimations()
        .find(
          (a) =>
            a instanceof CSSTransition && a.transitionProperty === 'box-shadow',
        );
      const timing = shadow?.effect?.getComputedTiming();
      return {
        delay: Number(shadow?.effect?.getTiming().delay ?? 0),
        duration: Number(timing?.duration ?? 0),
        lifted: getComputedStyle(el).boxShadow,
        above: getComputedStyle(el).zIndex,
        raised: parseFloat(getComputedStyle(el).top),
      };
    });
    expect(fall.delay).toBeGreaterThanOrEqual(400);
    expect(fall.duration).toBeGreaterThanOrEqual(300);
    expect(fall.lifted).toContain('32px');
    expect(fall.above).toBe('1');
    expect(fall.raised).toBeLessThan(0);
    await settled(page);
    expect(
      await row.evaluate((el) => [
        getComputedStyle(el).boxShadow,
        getComputedStyle(el).top,
      ]),
    ).toEqual(['none', '0px']);
  });

  test('a team climbing on stage flies the whole way, the window travelling with it', async ({
    page,
  }) => {
    // Every frame of a climb up 148 places is stepped and read.
    test.setTimeout(120_000);
    const base = ceremony({ placed: 20 });
    const team = base.rows[150]!;
    let feed: object = {
      ...base,
      focus: { user_id: team.user_id, moment: 'armed', problem: 0 },
    };
    await open(page, [
      studio('GET /show', () => show('ceremony')),
      ['GET', at(`${FEED}/ceremony`), () => feed],
    ]);
    await expect(page.locator('.row.featured')).toContainText(
      team.display_name,
    );
    const watching = watchBoard(page);
    const rows = climbed(base.rows, 150, 2);
    feed = {
      ...base,
      rows,
      focus: { user_id: team.user_id, moment: 'revealed', problem: 0 },
    };
    const watched = await watching;
    expectNoJumps(watched);
    await landed(page);
    // It is lifted the whole way and never leaves the window, which runs
    // the board past it.
    const flying = watched.frames.filter((f) => f.flying === team.display_name);
    expect(flying.length).toBeGreaterThan(watched.frames.length / 2);
    for (const f of flying) {
      const y = f.tops[team.display_name]!;
      expect(y).toBeGreaterThanOrEqual(watched.view.top - 1);
      expect(y).toBeLessThanOrEqual(watched.view.bottom - ROW + 1);
    }
    // It lands third, among the rows the window settles on, no longer lifted.
    const row = page.locator('.row.featured');
    await expect(row).not.toHaveClass(/flying/);
    await expect(row.locator('.num')).toHaveText(String(rows[2]!.solved));
    await expectAt(page, row, 2);
    // Only the window's rows stay in the page once it has landed.
    expect(await page.locator('.board .row').count()).toBeLessThanOrEqual(20);
  });

  test('the ceremony shows where unplaced teams stand, muted, counts through them in a climb, and firms a place once final', async ({
    page,
  }) => {
    const base = ceremony({ placed: 20 });
    const team = base.rows[40]!;
    let feed: object = {
      ...base,
      focus: { user_id: team.user_id, moment: 'armed', problem: 0 },
    };
    await open(page, [
      studio('GET /show', () => show('ceremony')),
      ['GET', at(`${FEED}/ceremony`), () => feed],
    ]);
    const row = page.locator('.board .row.featured');
    await expect(row).toContainText(team.display_name);
    // An unplaced team shows where it stands, muted.
    await expect(row.locator('.rank')).toHaveText(String(team.position));
    await expect(row.locator('.rank')).toHaveClass(/\bso-far\b/);
    const watching = watchBoard(page);
    const rows = climbed(base.rows, 40, 30);
    feed = {
      ...base,
      rows,
      focus: { user_id: team.user_id, moment: 'revealed', problem: 0 },
    };
    const watched = await watching;
    expectNoJumps(watched);
    await landed(page);
    // It counts down through the positions of the teams it passes.
    const passed = [
      ...new Set(watched.frames.map((f) => f.passing).filter(Boolean)),
    ].map(Number);
    expect(passed.length).toBeGreaterThan(3);
    expect(passed).toEqual([...passed].sort((a, b) => b - a));
    expect(passed.at(-1)).toBe(rows[30]!.position);
    await expect(row.locator('.rank')).toHaveText(String(rows[30]!.position));
    await expect(row.locator('.rank')).toHaveClass(/\bso-far\b/);
    // The press that places it makes the number final.
    feed = {
      ...base,
      rows: rows.map((r, i) => (i === 30 ? { ...r, rank: r.position } : r)),
      focus: { user_id: team.user_id, moment: 'placed' },
    };
    await expect(row.locator('.rank')).not.toHaveClass(/\bso-far\b/);
    await expect(row.locator('.rank')).toHaveText(String(rows[30]!.position));
  });

  test('a ceremony row that carries no position shows no number', async ({
    page,
  }) => {
    const base = ceremony({ placed: 20 });
    const bare = base.rows[5]!;
    const rows = base.rows.map((r, i) => {
      if (i !== 5) return r;
      const { position: _, ...rest } = r;
      return rest;
    });
    await open(page, [
      studio('GET /show', () => show('ceremony')),
      ['GET', at(`${FEED}/ceremony`), () => ({ ...base, rows })],
    ]);
    await expect(page.locator('.board .row').first()).toBeVisible();
    await expect(
      page
        .locator('.board .row', { hasText: bare.display_name })
        .locator('.rank'),
    ).toHaveText('');
  });

  test('a row climbing into the window slides in across its edge, its rank counting the places', async ({
    page,
  }) => {
    let rows = board(false).rows;
    await openBoard(page, () => rows);
    const team = rows[39]!;
    const watching = watchBoard(page);
    rows = climbed(rows, 39, 4);
    const watched = await watching;
    expectNoJumps(watched);
    await landed(page);
    // It counts down through the places it passes, ending on its own.
    const passed = [
      ...new Set(watched.frames.map((f) => f.passing).filter(Boolean)),
    ].map(Number);
    expect(passed.length).toBeGreaterThan(3);
    expect(passed).toEqual([...passed].sort((a, b) => b - a));
    expect(passed.at(-1)).toBe(5);
    await expect(
      page
        .locator('.board .row', { hasText: team.display_name })
        .locator('.rank'),
    ).toHaveText('5');
  });

  test('a page turn scrolls the board, not cuts it', async ({ page }) => {
    const rows = board(false).rows;
    let params = { page: 0 };
    const live = board(false);
    await open(page, [
      studio('GET /show', () => show('board', params, params.page + 1)),
      ['GET', at(`${FEED}/board`), () => ({ ...live, rows })],
    ]);
    await expect(page.locator('.board .row').first()).toBeVisible();
    await settled(page);
    const watching = watchBoard(page);
    params = { page: 1 };
    const watched = await watching;
    expectNoJumps(watched);
    await landed(page);
    // One board scrolled: the first page's last row is still in the page
    // part of the way.
    expect(
      watched.frames.some((f) => f.tops[rows[12]!.display_name] !== undefined),
    ).toBe(true);
    await expect(page.locator('.board .row .team').first()).toBeVisible();
  });

  test('a climb past teams tied on rank counts the shared rank', async ({
    page,
  }) => {
    // Places 6 to 9 share rank 6.
    let rows = board(false).rows.map((row, i) =>
      i >= 5 && i <= 8 ? { ...row, rank: 6 } : row,
    );
    await openBoard(page, () => rows);
    const watching = watchBoard(page);
    rows = climbed(rows, 11, 2);
    const watched = await watching;
    expectNoJumps(watched);
    await landed(page);
    const passed = watched.frames.map((f) => f.passing).filter(Boolean);
    expect(passed).toContain('7');
    expect(passed.filter((p) => p === '7').length).toBeGreaterThan(1);
  });

  test('a disqualified team passed by a climber steps aside and stays marked out', async ({
    page,
  }) => {
    let rows = board(false).rows.map((row, i) =>
      i === 6 ? { ...row, disqualified: true } : row,
    );
    const out = rows[6]!;
    await openBoard(page, () => rows);
    const watching = watchBoard(page);
    rows = climbed(rows, 10, 3);
    expectNoJumps(await watching);
    await landed(page);
    const row = page.locator('.board .row', { hasText: out.display_name });
    await expect(row).toHaveClass(/\bout\b/);
    await expectAt(page, row, 7);
  });

  test('the featured team at the top and at the foot of the board moves inside the window', async ({
    page,
  }) => {
    let rows = board(false).rows;
    let around = rows[1]!.user_id;
    const live = board(false);
    await open(page, [
      studio('GET /show', () => show('board', { around }, around)),
      ['GET', at(`${FEED}/board`), () => ({ ...live, rows })],
    ]);
    await expect(page.locator('.board .row.featured')).toBeVisible();
    await settled(page);
    // Second to first: the window stays at the top; the two swap.
    let watching = watchBoard(page);
    rows = climbed(rows, 1, 0);
    expectNoJumps(await watching);
    await landed(page);
    const featured = page.locator('.board .row.featured');
    await expectAt(page, featured, 0);
    // The last team climbs five places: the window stays at the foot.
    around = rows.at(-1)!.user_id;
    await expect(featured).toContainText(rows.at(-1)!.display_name);
    await landed(page);
    watching = watchBoard(page);
    rows = climbed(rows, rows.length - 1, rows.length - 6);
    expectNoJumps(await watching);
    await landed(page);
    await expectAt(page, featured, 13 - 6);
  });

  test('a flying row shows where its move has it, however far down the board', async ({
    page,
  }) => {
    let rows = board(false).rows;
    const around = rows.at(-1)!.user_id;
    const live = board(false);
    await open(page, [
      studio('GET /show', () => show('board', { around })),
      ['GET', at(`${FEED}/board`), () => ({ ...live, rows })],
    ]);
    await expect(page.locator('.board .row.featured')).toBeVisible();
    await settled(page);
    rows = climbed(rows, rows.length - 1, rows.length - 6);
    // Held a third of the way, lifted: the row shows on the sheet where
    // its move has it, not scaled away from it by its depth on the sheet.
    const off = await page.evaluate(async () => {
      const flier = () =>
        document.querySelector<HTMLElement>('.board .row.flying');
      while (!flier() || flier()!.getAnimations().length === 0) {
        await new Promise((r) => requestAnimationFrame(r));
      }
      const row = flier()!;
      const moves = Array.from(
        document.querySelectorAll('.board .row, .board .sheet'),
      ).flatMap((el) => el.getAnimations());
      for (const a of moves) {
        a.pause();
        const end = Number(a.effect?.getComputedTiming().endTime ?? 0);
        a.currentTime = end / 3;
      }
      await new Promise((r) =>
        requestAnimationFrame(() => requestAnimationFrame(r)),
      );
      const style = getComputedStyle(row);
      const moved =
        style.transform === 'none'
          ? 0
          : new DOMMatrixReadOnly(style.transform).m42;
      const held =
        style.translate === 'none'
          ? 0
          : parseFloat(style.translate.split(' ')[1] ?? '0');
      const sheet = document.querySelector('.board .sheet')!;
      const shown =
        row.getBoundingClientRect().top +
        row.getBoundingClientRect().height / 2 -
        sheet.getBoundingClientRect().top;
      // Its rise off the board is its own, apart from the move.
      const rise = parseFloat(style.top);
      return shown - (moved + held + rise + row.offsetHeight / 2);
    });
    expect(Math.abs(off)).toBeLessThan(1);
  });

  test('a climb that comes while the window scrolls carries the scroll on', async ({
    page,
  }) => {
    let rows = board(false).rows;
    let params = { page: 0 };
    const live = board(false);
    await open(page, [
      studio('GET /show', () => show('board', params, params.page + 1)),
      ['GET', at(`${FEED}/board`), () => ({ ...live, rows })],
    ]);
    await expect(page.locator('.board .row').first()).toBeVisible();
    await settled(page);
    // The window starts down to page two and is held a tenth of the way.
    params = { page: 1 };
    await page.locator('.board .sheet').evaluate(async (sheet) => {
      while (sheet.getAnimations().length === 0) {
        await new Promise((r) => requestAnimationFrame(r));
      }
      for (const a of sheet.getAnimations()) {
        a.pause();
        a.currentTime = Number(a.effect?.getComputedTiming().endTime) / 10;
      }
    });
    // A team on page two climbs two places while the window is on its
    // way, landing before the window does.
    const team = rows[24]!;
    rows = climbed(rows, 24, 22);
    await expect(
      page.locator('.board .row.flying', { hasText: team.display_name }),
    ).toBeVisible();
    const watched = await watchBoard(page);
    expectNoJumps(watched);
    await landed(page);
    // The window reaches page two, the climber in it.
    await expectAt(
      page,
      page.locator('.board .row', { hasText: team.display_name }),
      9,
    );
  });

  test('a climb that lands while another climb runs starts every row from where it shows', async ({
    page,
  }) => {
    let rows = board(false).rows;
    const live = board(false);
    await open(page, [
      studio('GET /show', () => show('board')),
      ['GET', at(`${FEED}/board`), () => ({ ...live, rows })],
    ]);
    await expect(page.locator('.board .row').first()).toBeVisible();
    await settled(page);
    // Every move holds where it is from here on.
    const cdp = await page.context().newCDPSession(page);
    await cdp.send('Animation.enable');
    await cdp.send('Animation.setPlaybackRate', { playbackRate: 0 });
    const first = rows[12]!;
    rows = climbed(rows, 12, 7);
    await expect(
      page.locator('.board .row.flying', { hasText: first.display_name }),
    ).toBeVisible();
    // A tenth of a second into the climb: the rows it has yet to reach
    // still wait in their places.
    const tops = (advance: boolean) =>
      page.locator('.board').evaluate((board, advance) => {
        for (const a of advance ? board.getAnimations({ subtree: true }) : []) {
          if (Number(a.currentTime) < 100) a.currentTime = 100;
        }
        return Object.fromEntries(
          Array.from(board.querySelectorAll('.row')).map((row) => [
            row.querySelector('.team')?.textContent ?? '',
            Math.round(row.getBoundingClientRect().top),
          ]),
        );
      }, advance);
    const before = await tops(true);
    // The team just below the climber climbs to third.
    const second = rows[11]!;
    rows = climbed(rows, 11, 2);
    await expect(
      page.locator('.board .row.flying', { hasText: second.display_name }),
    ).toBeVisible();
    const after = await tops(false);
    for (const [name, top] of Object.entries(before)) {
      if (name in after)
        expect({ name, top: after[name] }).toEqual({ name, top });
    }
    // From there no row but the flier moves faster than a step aside,
    // however far from its new place the first climb left it: a row
    // eased one place over STEP_MS moves at most 5.06 px a frame.
    const { frames } = await watchBoard(page);
    for (let k = 1; k < frames.length; k++) {
      for (const [name, y] of Object.entries(frames[k]!.onSheet)) {
        const was = frames[k - 1]!.onSheet[name];
        if (name === frames[k]!.flying || was === undefined) continue;
        expect(Math.abs(y - was), `${name} in frame ${k}`).toBeLessThan(6);
      }
    }
  });

  test('a row the first climb left far from its place rides lifted over the rows it passes when a second lands', async ({
    page,
  }) => {
    let rows = board(false).rows;
    const live = board(false);
    await open(page, [
      studio('GET /show', () => show('board')),
      ['GET', at(`${FEED}/board`), () => ({ ...live, rows })],
    ]);
    await expect(page.locator('.board .row').first()).toBeVisible();
    await settled(page);
    const cdp = await page.context().newCDPSession(page);
    await cdp.send('Animation.enable');
    await cdp.send('Animation.setPlaybackRate', { playbackRate: 0 });
    const first = rows[12]!;
    rows = climbed(rows, 12, 7);
    await expect(
      page.locator('.board .row.flying', { hasText: first.display_name }),
    ).toBeVisible();
    await page.locator('.board').evaluate((board) => {
      for (const a of board.getAnimations({ subtree: true })) {
        if (Number(a.currentTime) < 100) a.currentTime = 100;
      }
    });
    const second = rows[11]!;
    rows = climbed(rows, 11, 2);
    await expect(
      page.locator('.board .row.flying', { hasText: second.display_name }),
    ).toBeVisible();
    // No two rows on the board's level ever show over each other: a row
    // that passes others is lifted over them.
    const { frames } = await watchBoard(page);
    for (const [k, frame] of frames.entries()) {
      // Only the two climbers ride lifted: the rows that step aside
      // together stay on the board's level.
      expect(frame.lifted.length, `lifted in frame ${k}`).toBeLessThanOrEqual(
        2,
      );
      const level = Object.entries(frame.onSheet).filter(
        ([name]) => !frame.lifted.includes(name),
      );
      for (const [i, [a, ya]] of level.entries()) {
        for (const [b, yb] of level.slice(i + 1)) {
          expect(
            Math.abs(ya - yb),
            `${a} over ${b} in frame ${k}`,
          ).toBeGreaterThan(ROW - 2);
        }
      }
    }
  });

  test('a board shorter than the window moves its rows in place', async ({
    page,
  }) => {
    let rows = board(false, { teams: 8 }).rows;
    const live = board(false, { teams: 8 });
    await open(page, [
      studio('GET /show', () => show('board', { page: 0 })),
      ['GET', at(`${FEED}/board`), () => ({ ...live, rows })],
    ]);
    await expect(page.locator('.board .row')).toHaveCount(8);
    await settled(page);
    const team = rows[7]!;
    const watching = watchBoard(page);
    rows = climbed(rows, 7, 0);
    const watched = await watching;
    expectNoJumps(watched);
    await landed(page);
    expect(watched.frames.some((f) => f.flying === team.display_name)).toBe(
      true,
    );
    const row = page.locator('.board .row', { hasText: team.display_name });
    await expectAt(page, row, 0);
    await expect(page.locator('.board .row')).toHaveCount(8);
  });
});

test.describe('program overlay replay', () => {
  test.afterEach(({ page }) => page.unrouteAll({ behavior: 'ignoreErrors' }));
  test.skip(
    ({ viewport }) => (viewport?.width ?? 0) < 1000,
    'a 1920×1080 frame',
  );

  const PLAYBACK = 'http://relay.test:9996';
  const REPLAY_TOKEN = 'rt_e2e_token';
  /** The relay's clock runs this far ahead of the server's. */
  const RELAY_AHEAD_MS = 90_000;
  const TOKEN = SHOW.replace(/\/show$/, '/replay/token');
  const END = SHOW.replace(/\/show$/, '/replay/end');
  const team = board(false).rows[3]!;
  const path = `c1/u${team.user_id}/cam`;
  const iso = (ms: number) => new Date(ms).toISOString();

  /** A replay of `team` on air since `atMs`, its verdict at `verdictAtMs`. */
  const replayShow = (verdictAtMs: number, atMs = NOW - 1_000): Show => ({
    ...show('replay', { team: team.user_id, verdict_at_ms: verdictAtMs }, 7),
    aired: {
      team: team.user_id,
      verdict_at_ms: verdictAtMs,
      why: { key: 'first-solve', team: team.user_id, problem: 'C' },
      at_ms: atMs - 1_000,
    },
    replay: { at_ms: atMs, back: { scene: 'board', params: {} } },
  });

  /** A second of the canvas the fake relay paints, as WebM: a real clip
      the overlay plays to its end. */
  const recordClip = (page: Page) =>
    page.evaluate(async () => {
      const canvas = document.createElement('canvas');
      canvas.width = 320;
      canvas.height = 180;
      const paint = canvas.getContext('2d')!;
      const stream = canvas.captureStream(25);
      const recorder = new MediaRecorder(stream, { mimeType: 'video/webm' });
      const parts: Blob[] = [];
      recorder.ondataavailable = (event) => parts.push(event.data);
      const stopped = new Promise((done) => (recorder.onstop = done));
      let hue = 0;
      const timer = setInterval(() => {
        hue = (hue + 9) % 360;
        paint.fillStyle = `hsl(${hue} 70% 50%)`;
        paint.fillRect(0, 0, 320, 180);
      }, 40);
      recorder.start();
      await new Promise((done) => setTimeout(done, 1_000));
      recorder.stop();
      await stopped;
      clearInterval(timer);
      const bytes = new Uint8Array(await new Blob(parts).arrayBuffer());
      return Array.from(bytes);
    });

  /**
   * The relay's playback server: lists `recorded` and serves `clip` for a
   * request that shows the replay token as a bearer token, and records
   * every request.
   */
  async function servePlayback(
    page: Page,
    recorded: { start: string; duration: number }[],
    clip: number[] | null,
  ) {
    const asked: { url: URL; bearer: string | null }[] = [];
    const cors = {
      'Access-Control-Allow-Origin': '*',
      'Access-Control-Allow-Headers': 'Authorization',
    };
    await page.route(`${PLAYBACK}/**`, (route, request) => {
      if (request.method() === 'OPTIONS') {
        return route.fulfill({ status: 204, headers: cors });
      }
      const url = new URL(request.url());
      const bearer = request.headers()['authorization'] ?? null;
      asked.push({ url, bearer });
      if (bearer !== `Bearer ${REPLAY_TOKEN}`) {
        return route.fulfill({ status: 401, headers: cors });
      }
      if (url.pathname === '/list') {
        return route.fulfill({ headers: cors, json: recorded });
      }
      if (url.pathname === '/get' && clip) {
        return route.fulfill({
          headers: { ...cors, 'Content-Type': 'video/mp4' },
          body: Buffer.from(clip),
        });
      }
      return route.fulfill({ status: 404, headers: cors });
    });
    return asked;
  }

  const routes = (
    verdictAtMs: number,
    clip: string | null = null,
  ): MockRoute[] => [
    studio('GET /show', () => replayShow(verdictAtMs)),
    studio('GET /feeds', () =>
      feeds({ relay_url: RELAY, tokens_enforced: true }),
    ),
    [
      'GET',
      at(TOKEN),
      () => ({
        token: REPLAY_TOKEN,
        clip,
        recorded_from_ms: verdictAtMs - 3_000 + RELAY_AHEAD_MS,
        expires_in_secs: 60,
        base: PLAYBACK,
        path,
      }),
    ],
    ['POST', at(END), () => ({ ended: true })],
  ];

  test('plays the team’s webcam around the verdict under a REPLAY mark, then reports the end', async ({
    page,
  }) => {
    const clip = await (async () => {
      await page.goto('about:blank');
      return recordClip(page);
    })();
    const verdict = NOW - 10_000;
    const asked = await servePlayback(
      page,
      // The webcam dropped 2 s ago, after the clip.
      [{ start: iso(NOW + RELAY_AHEAD_MS - 60_000), duration: 58 }],
      clip,
    );
    const ended = page.waitForRequest((request) =>
      request.url().endsWith('/replay/end'),
    );
    const { leaked, unanswered } = await open(page, routes(verdict));
    const screen = page.locator('.bc-screen');
    await expect(screen).toHaveAttribute('data-scene', 'replay');
    await expect(screen.getByTestId('replay-mark')).toHaveText('REPLAY');
    await expect(screen.locator('.focusbar .name')).toHaveText(
      team.display_name,
    );
    const request = await ended;
    expect(request.postDataJSON()).toEqual({
      at_ms: NOW - 1_000,
      unavailable: false,
    });
    // The clip: from 3 s before the verdict, 10 s long, of the team's
    // webcam, asked with the replay token as a bearer token alone.
    const get = asked.find((ask) => ask.url.pathname === '/get')!;
    expect(get.url.searchParams.get('path')).toBe(path);
    expect(get.url.searchParams.get('start')).toBe(
      iso(verdict - 3_000 + RELAY_AHEAD_MS),
    );
    expect(get.url.searchParams.get('duration')).toBe('10');
    expect(asked.every((ask) => ask.bearer === `Bearer ${REPLAY_TOKEN}`)).toBe(
      true,
    );
    expect(asked.every((ask) => !ask.url.href.includes(REPLAY_TOKEN))).toBe(
      true,
    );
    expect(leaked).toEqual([]);
    expect(unanswered).toEqual([]);
  });

  test('plays the clip the team’s machine sent when the relay did not record it', async ({
    page,
  }) => {
    await page.goto('about:blank');
    const clip = Buffer.from(await recordClip(page));
    const address = `http://relay.test:8890/clip?user=${team.user_id}&verdict=${NOW - 10_000}`;
    const bearers: (string | null)[] = [];
    await page.route('http://relay.test:8890/**', (route, request) => {
      const cors = {
        'Access-Control-Allow-Origin': '*',
        'Access-Control-Allow-Headers': 'Authorization',
      };
      if (request.method() === 'OPTIONS') {
        return route.fulfill({ status: 204, headers: cors });
      }
      expect(request.url()).toBe(address);
      bearers.push(request.headers()['authorization'] ?? null);
      return route.fulfill({
        headers: { ...cors, 'Content-Type': 'video/mp4' },
        body: clip,
      });
    });
    const asked = await servePlayback(page, [], null);
    const ended = page.waitForRequest((request) =>
      request.url().endsWith('/replay/end'),
    );
    await open(page, routes(NOW - 10_000, address));
    expect((await ended).postDataJSON()).toEqual({
      at_ms: NOW - 1_000,
      unavailable: false,
    });
    expect(bearers).toEqual([`Bearer ${REPLAY_TOKEN}`]);
    expect(asked).toEqual([]);
  });

  for (const [locale, mark, story] of [
    ['en', 'REPLAY', 'First to solve C'],
    ['zh-CN', '回放', 'C 题一血'],
  ] as const) {
    test(`waits for the end of the clip to be recorded, showing the team photo (${locale})`, async ({
      page,
    }, info) => {
      await page.addInitScript((lang) => {
        if (lang !== 'en') localStorage.setItem('broccoli-locale', lang);
      }, locale);
      // The verdict was 2 s ago: its clip ends 5 s from now.
      const asked = await servePlayback(page, [], null);
      const { unanswered } = await open(page, routes(NOW - 2_000));
      const screen = page.locator('.bc-screen');
      await expect(screen.getByTestId('replay-mark')).toHaveText(mark);
      await expect(screen.getByTestId('replay-story')).toContainText(story);
      // The card beside the clip draws no second picture of the team.
      await expect(screen.locator('.tc .photo')).toHaveCount(0);
      const clip = screen.getByTestId('replay-clip');
      await expect(clip).toHaveAttribute('data-state', 'waiting');
      await expect(clip.locator('.fallback img')).toBeVisible();
      expect(asked).toEqual([]);
      expect(unanswered).toEqual([]);
      await settled(page);
      await page.evaluate(() => document.fonts.ready);
      await page.screenshot({ path: info.outputPath(`replay-${locale}.png`) });
    });
  }

  test('a relay that does not answer makes the replay unavailable within seconds', async ({
    page,
  }) => {
    // The playback server takes the request and never answers.
    let listed = false;
    await page.route(`${PLAYBACK}/**`, (route, request) => {
      if (request.method() === 'OPTIONS') {
        return route.fulfill({
          status: 204,
          headers: {
            'Access-Control-Allow-Origin': '*',
            'Access-Control-Allow-Headers': 'Authorization',
          },
        });
      }
      listed = true;
      return new Promise<void>(() => {});
    });
    const ended = page.waitForRequest((request) =>
      request.url().endsWith('/replay/end'),
    );
    await open(page, routes(NOW - 10_000));
    await expect.poll(() => listed).toBe(true);
    await page.clock.runFor(3_500);
    expect((await ended).postDataJSON()).toEqual({
      at_ms: NOW - 1_000,
      unavailable: true,
    });
    await expect(page.getByTestId('replay-clip')).toHaveAttribute(
      'data-state',
      'failed',
    );
  });

  test('a clip the relay did not record whole is reported unavailable, and the photo stays', async ({
    page,
  }) => {
    // The webcam dropped inside the clip: two stretches around the verdict.
    const verdict = NOW - 10_000;
    await servePlayback(
      page,
      [
        { start: iso(NOW - 60_000), duration: 49 },
        { start: iso(NOW - 9_000), duration: 9 },
      ],
      null,
    );
    const ended = page.waitForRequest((request) =>
      request.url().endsWith('/replay/end'),
    );
    await open(page, routes(verdict));
    expect((await ended).postDataJSON()).toEqual({
      at_ms: NOW - 1_000,
      unavailable: true,
    });
    const clip = page.getByTestId('replay-clip');
    await expect(clip).toHaveAttribute('data-state', 'failed');
    await expect(clip.locator('.fallback img')).toBeVisible();
  });
});
