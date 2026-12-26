import { readFileSync } from 'node:fs';

import {
  ErrorReply,
  expect,
  mockApi,
  type MockRoute,
  NOW,
  type Page,
  runClockUntil,
  test,
} from '../../../../packages/web/e2e/api';
import { HOVER_DWELL_MS } from '../src/console/looking';
import type {
  Auto,
  Presets,
  ReplayOffer,
  Served,
  Shot,
  Show,
  Suggestion,
  Unoffered,
} from '../src/contract.gen';
import {
  board,
  broadcastKey,
  capture,
  danmaku,
  FEED,
  feeds,
  relayStatus,
  runs,
  servePictures,
  show,
} from './data';
import { serveRelay } from './relay';
import { keyOf, studio } from './studio';

// The director console: preview and program drawn from what a broadcast key
// reads, the next shot built below, Take, Undo and Hold, and every overlay's
// health.

const KEY = keyOf('overlay', 'console');
/** The runs feed with 今天也要AC's first solve of C. */
function firstSolveOfC() {
  const feed = runs(false);
  feed.runs[1] = {
    ...feed.runs[1]!,
    status: 'judged',
    accepted: true,
    verdict: 'Accepted',
    first_solve: true,
    label: 'C',
    user_id: 1003,
    display_name: '今天也要AC',
  };
  return feed;
}

/** The engine's suggestion of 今天也要AC's first solve of C. */
const FIRST_SOLVE_OF_C: Suggestion = {
  id: 'first-solve:C',
  shot: { scene: 'first-solve', params: { problem: 'C' } },
  reason: { key: 'first-solve', team: 1003, problem: 'C' },
  stakes: 'high',
  expires_at_seconds: 99_999,
};

/** The engine's suggestion of a team card, at normal stakes. */
const NEW_LEADER: Suggestion = {
  id: 'new-leader:1001',
  shot: { scene: 'team', params: { team: 1001 } },
  reason: { key: 'new-leader', team: 1001 },
  stakes: 'normal',
  expires_at_seconds: 99_999,
};

const at = (path: string) => new RegExp(`^${path.replace(/[/.]/g, '\\$&')}$`);

/** The studio's show as the mocked server keeps it, moved by the console. */
class FakeShow {
  version = 1;
  program: Shot = { scene: 'board', params: {} };
  preview: Shot = { scene: 'board', params: {} };
  previous: Shot | null = null;
  held = false;
  pinned_run: number | null = null;
  /** Who made the last move. */
  by = 'admin';
  /** Epoch milliseconds of the last move by hand. */
  manualAt: number | null = null;
  moves: { action: string; version: number }[] = [];
  slates: { id: number; name: string; version: number }[] = [];
  presets: Presets = { version: 0, lower_thirds: [], notices: [] };
  auto: Auto = { driver: null, paused: false, own: null, last: null };
  /**
   * The engine's list as studio serves it: posted half a second ago and
   * empty unless a check fills it; `heard_ms_ago` null before any post.
   */
  suggestions: Pick<Served, 'heard_ms_ago' | 'stale' | 'list'> = {
    heard_ms_ago: 500,
    stale: false,
    list: [],
  };
  /** Epoch milliseconds program last changed by Auto. */
  onAirAt: number | null = null;
  /** The replay the server offers, if any, or why none. */
  replayOffer: ReplayOffer | null = null;
  replayUnoffered: Unoffered | null = null;
  /** The Auto switches the console sent, with their bodies. */
  autoMoves: { action: string; body: Record<string, unknown> }[] = [];

  body(): Show {
    return {
      ...show(this.program.scene, this.program.params, this.version),
      preview: this.preview,
      previous: this.previous,
      held: this.held,
      pinned_run: this.pinned_run,
      changed_by: this.by,
      auto: this.auto,
      on_air_at_ms: this.onAirAt,
      manual_at_ms: this.manualAt,
      ...(this.replayOffer ? { replay_offer: this.replayOffer } : {}),
      ...(!this.replayOffer && this.replayUnoffered
        ? { replay_unoffered: this.replayUnoffered }
        : {}),
      // The story offered is the last one on air.
      aired: this.replayOffer
        ? {
            team: this.replayOffer.team,
            verdict_at_ms: this.replayOffer.verdict_at_ms,
            why: this.replayOffer.why,
            at_ms: NOW - 1_000,
          }
        : null,
    };
  }
}

const source = (name: string, health: string, showing = 'board') => ({
  source: name,
  kind: 'overlay',
  health,
  key_label: 'OBS',
  key_hint: '3abc',
  issues: [],
  showing,
  show_version: 1,
  data_age_ms: health === 'behind' ? 7_000 : 200,
  release: 'studio@0.1.0',
  address: null,
  first_seen_at: '2026-06-01T09:00:00Z',
  last_seen_at: '2026-06-01T10:00:00Z',
});

async function open(
  page: Page,
  {
    routes = [],
    sources = [source('program@obs-main', 'live')],
    before,
    state = new FakeShow(),
  }: {
    /** The show, shared by consoles open on it together. */
    state?: FakeShow;
    routes?: MockRoute[];
    sources?: unknown[];
    /** Routes of the check's own, over the mocked API's. */
    before?: (page: Page) => Promise<unknown>;
  } = {},
) {
  await page.setViewportSize({ width: 1440, height: 1100 });
  const unanswered = await mockApi(page, 'admin', {
    plugins: ['studio'],
    pluginRoutes: [
      ...routes,
      studio('GET /show', () => state.body()),
      ['GET', at(`${FEED}/board`), () => board(false)],
      [
        'POST',
        /^\/contests\/1\/broadcast-keys$/,
        () => ({ key: KEY, broadcast_key: broadcastKey(9, 'console') }),
      ],
      ['GET', /^\/contests\/1\/broadcast\/sources$/, () => ({ sources })],
      studio('GET /slates', () => ({
        slates: state.slates.map((s) => ({
          ...s,
          changed_at_ms: 0,
          changed_by: 'admin',
          pictures: [],
        })),
        max: 100,
      })),
      studio('GET /slates/{slate_id}', (url) => {
        const id = Number(url.pathname.split('/').pop());
        const slate = state.slates.find((s) => s.id === id)!;
        return {
          ...slate,
          version: Number(url.searchParams.get('version')),
          slate: {
            theme: 'default',
            background: { source: 'theme', fit: 'cover' },
            blocks: [
              {
                id: 'head',
                kind: 'text',
                x: 96,
                y: 432,
                w: 1728,
                h: 216,
                props: {
                  text: `${slate.name} v${url.searchParams.get('version')}`,
                  role: 'display',
                  align: 'center',
                  weight: 'bold',
                  colour: 'paper',
                },
              },
            ],
          },
        };
      }),
      studio('GET /log', () => ({ entries: [] })),
      studio('GET /suggestions', () => ({
        version: 1,
        engine: 'director@0.1.0',
        ...state.suggestions,
      })),
    ],
  });
  // The moves, answered from the fake show, refusing a stale version as
  // the server does.
  await page.route(
    /\/api\/v1\/p\/studio\/api\/plugins\/studio\/contests\/1\/(preview|take|undo|hold|pin|slates\/\d+\/update-on-air)$/,
    (route, request) => {
      const action = new URL(request.url()).pathname.split('/').pop()!;
      const body = request.postDataJSON() as {
        version: number;
        shot?: Shot;
        held?: boolean;
        run?: number | null;
      };
      if (body.version !== state.version) {
        return route.fulfill({
          status: 409,
          json: { code: 'studio.SHOW_CHANGED', message: 'changed' },
        });
      }
      state.moves.push({ action, version: body.version });
      state.version += 1;
      if (action === 'preview') {
        // The server readies a slate at its latest version.
        const shot = body.shot!;
        state.preview =
          shot.scene === 'slate'
            ? {
                ...shot,
                params: {
                  ...shot.params,
                  version: state.slates.find((s) => s.id === shot.params.slate)
                    ?.version,
                },
              }
            : shot;
      }
      if (action === 'update-on-air') {
        const latest = state.slates.find(
          (s) => s.id === state.program.params.slate,
        )!.version;
        // A preview of the same slate moves with it, as on the server.
        if (state.preview.params.slate === state.program.params.slate) {
          state.preview = {
            ...state.preview,
            params: { ...state.preview.params, version: latest },
          };
        }
        state.program = {
          ...state.program,
          params: { ...state.program.params, version: latest },
        };
      }
      if (action === 'take') {
        state.previous = state.program;
        state.program = state.preview;
      }
      if (action === 'undo' && state.previous) {
        [state.program, state.previous] = [state.previous, state.program];
      }
      if (action === 'hold') state.held = body.held!;
      if (action === 'pin') state.pinned_run = body.run ?? null;
      return route.fulfill({ json: state.body() });
    },
  );
  // Auto's switches: the fake takes every one on the current show. Auto's
  // cuts are the server's, made as suggestions are posted; a check makes
  // one by changing the fake's show. A move on an older show is refused,
  // as the server does.
  await page.route(
    /\/api\/v1\/p\/studio\/api\/plugins\/studio\/contests\/1\/auto\/(on|off|pause|cut|return|beat)$/,
    (route, request) => {
      const action = new URL(request.url()).pathname.split('/').pop()!;
      const body = request.postDataJSON() as Record<string, unknown>;
      state.autoMoves.push({ action, body });
      if (body.version !== state.version) {
        return route.fulfill({
          status: 409,
          json: { code: 'studio.SHOW_CHANGED', message: 'changed' },
        });
      }
      state.version += 1;
      if (action === 'on') {
        state.auto = {
          ...state.auto,
          driver: { by: 'admin', on_at_ms: Date.now() },
          paused: false,
        };
      }
      if (action === 'off') {
        state.auto = {
          ...state.auto,
          driver: null,
          own: null,
          last: {
            kind: 'off',
            reason: 'turned-off',
            by: 'admin',
            at_ms: Date.now(),
          },
        };
      }
      if (action === 'pause') {
        state.auto = { ...state.auto, paused: body.paused as boolean };
      }
      return route.fulfill({ json: state.body() });
    },
  );
  // The desk's presets, read and replaced whole.
  await page.route(
    /\/api\/v1\/p\/studio\/api\/plugins\/studio\/contests\/1\/presets$/,
    (route, request) => {
      if (request.method() === 'PUT') {
        const body = request.postDataJSON() as FakeShow['presets'];
        if (body.version !== state.presets.version) {
          return route.fulfill({
            status: 409,
            json: { code: 'studio.PRESETS_CHANGED', message: '' },
          });
        }
        state.presets = { ...body, version: body.version + 1 };
      }
      return route.fulfill({ json: state.presets });
    },
  );
  await servePictures(page, KEY);
  await before?.(page);
  const keyed: string[] = [];
  page.on('request', (request) => {
    if (request.headers()['x-broadcast-key'] === KEY) keyed.push(request.url());
  });
  await page.goto('/contests/1/studio');
  await expect(page.getByTestId('studio-console')).toBeVisible();
  return { state, unanswered, keyed };
}

/** Waits until `page` has read the show `count` more times. */
async function showReads(page: Page, count: number) {
  for (let i = 0; i < count; i++) {
    await page.waitForRequest((request) => request.url().endsWith('/show'));
  }
}

const pane = (page: Page, which: 'preview' | 'program') =>
  page.locator(`[data-pane="${which}"]`);

test.describe('director console', () => {
  test.skip(
    ({ viewport }) => (viewport?.width ?? 0) < 1000,
    'a desk at laptop width',
  );

  test('reads the contest with its own broadcast key, the show as staff, and draws both monitors', async ({
    page,
  }) => {
    const { unanswered, keyed } = await open(page);
    await expect(
      pane(page, 'program').locator('.scene.in .board .row:not([aria-hidden])'),
    ).toHaveCount(13);
    await expect(
      pane(page, 'preview').locator('.scene.in .board .row:not([aria-hidden])'),
    ).toHaveCount(13);
    expect(keyed.some((url) => url.endsWith('/board'))).toBe(true);
    // The show is the desk's own, read as staff: a keyed read would leave
    // out who drives Auto.
    expect(keyed.some((url) => url.endsWith('/show'))).toBe(false);
    expect(
      await page.evaluate(() => localStorage.getItem('studio.console.key.1')),
    ).toBe(KEY);
    await page.getByRole('tab', { name: 'Overlays' }).click();
    await expect(page.locator('[data-standing="live"]')).toContainText(
      'program@obs-main',
    );
    expect(unanswered).toEqual([]);
  });

  test('never shows what the director’s own account may see', async ({
    page,
  }) => {
    // The board answers a signed-in organizer live results, and the key
    // the frozen board: the console must draw the frozen one.
    await open(page, {
      before: (p) =>
        p.route(/\/contests\/1\/board$/, (route, request) => {
          const keyedRead = request.headers()['x-broadcast-key'] === KEY;
          const answer = board(keyedRead);
          if (!keyedRead) answer.rows[0]!.display_name = 'LIVE RESULT LEAK';
          return route.fulfill({ json: answer });
        }),
    });
    await expect(pane(page, 'program').locator('.bar')).toContainText(
      'Board frozen',
    );
    await expect(page.getByTestId('studio-console')).not.toContainText(
      'LIVE RESULT LEAK',
    );
    // The standings filter finds teams on the frozen board only.
    await page.getByLabel('Filter teams').fill('LIVE');
    await expect(page.getByTestId('standings')).not.toContainText('LIVE');
    await expect(page.getByText('No team matches.')).toBeVisible();
  });

  test('Take readies the shot in preview, then puts it on air, in one order', async ({
    page,
  }) => {
    const { state } = await open(page);
    await page.locator('[role="radio"][data-scene="lower-third"]').click();
    await page.getByLabel('Name').fill('Li Hua');
    await page.getByLabel('Role').fill('Head judge');
    await expect(pane(page, 'preview').locator('.scene.in .l3')).toContainText(
      'Li Hua',
    );
    await page.getByTestId('take').click();
    await expect(pane(page, 'program').locator('.scene.in .l3')).toContainText(
      'Head judge',
    );
    // Each move built on the one before it: no stale version refused.
    expect(state.moves.map((m) => m.action).slice(-2)).toEqual([
      'preview',
      'take',
    ]);
    expect(state.program).toEqual({
      scene: 'lower-third',
      params: { name: 'Li Hua', role: 'Head judge' },
    });
    await page.getByRole('button', { name: /Undo/ }).click();
    await expect(
      pane(page, 'program').locator('.scene.in .board'),
    ).toBeVisible();
  });

  test('a preview the server is slow to answer is sent once, never again after the Take', async ({
    page,
  }) => {
    const { state } = await open(page);
    // The server holds its answers until let go.
    let letGo = () => {};
    const held = new Promise<void>((resolve) => (letGo = resolve));
    let asked = 0;
    await page.route(/\/contests\/1\/preview$/, async (route) => {
      asked += 1;
      await held;
      await route.fallback();
    });
    await page.clock.pauseAt(NOW + 60_000);
    await page.locator('[role="radio"][data-scene="blank"]').click();
    await page.getByTestId('take').click();
    await expect.poll(() => asked).toBe(1);
    // Well past the pause after which an edit is sent.
    await page.clock.runFor(2_000);
    await page.clock.resume();
    letGo();
    await expect.poll(() => state.program.scene).toBe('blank');
    // Moves go one at a time in the order made, so Undo lands after any
    // preview sent a second time.
    await page.getByRole('button', { name: /Undo/ }).click();
    await expect.poll(() => state.moves.at(-1)?.action).toBe('undo');
    expect(state.moves.map((m) => m.action)).toEqual([
      'preview',
      'take',
      'undo',
    ]);
  });

  test('Take airs the shot the console shows when it takes back a preview still being sent', async ({
    page,
  }) => {
    const { state } = await open(page);
    // The server holds its answers until let go.
    let letGo = () => {};
    const held = new Promise<void>((resolve) => (letGo = resolve));
    let asked = 0;
    await page.route(/\/contests\/1\/preview$/, async (route) => {
      asked += 1;
      await held;
      await route.fallback();
    });
    await page.locator('[role="radio"][data-scene="blank"]').click();
    await expect.poll(() => asked).toBe(1);
    // Back to what preview was, and on air, before the server answers.
    await page.locator('[role="radio"][data-scene="board"]').click();
    await expect(
      pane(page, 'preview').locator('.scene.in .board'),
    ).toBeVisible();
    await page.getByTestId('take').click();
    letGo();
    await expect
      .poll(() => state.moves.map((m) => m.action))
      .toEqual(['preview', 'preview', 'take']);
    expect(state.program.scene).toBe('board');
  });

  test('a preview the server refuses is said once and dropped, and preview shows what is ready', async ({
    page,
  }) => {
    const { state } = await open(page);
    let asked = 0;
    await page.route(/\/contests\/1\/preview$/, (route) => {
      asked += 1;
      return route.fulfill({
        status: 404,
        json: { code: 'studio.NO_SUCH_SLATE', message: 'No such slate' },
      });
    });
    await page.locator('[role="radio"][data-scene="stats"]').click();
    await expect.poll(() => asked).toBe(1);
    await expect(
      pane(page, 'preview').locator('.scene.in .board'),
    ).toBeVisible();
    for (let i = 0; i < 6; i++) await page.clock.runFor(1_000);
    expect(asked).toBe(1);
    expect(state.preview.scene).toBe('board');
  });

  test('a preview the server is too busy for is kept and sent again at a slow pace, said once', async ({
    page,
  }) => {
    const { state } = await open(page);
    let busy = true;
    let asked = 0;
    await page.route(/\/contests\/1\/preview$/, (route) => {
      if (!busy) return route.fallback();
      asked += 1;
      return route.fulfill({
        status: 503,
        json: { code: 'PLUGIN_UNAVAILABLE', message: 'busy' },
      });
    });
    await page.clock.pauseAt(NOW + 60_000);
    await page.locator('[role="radio"][data-scene="stats"]').click();
    await page.clock.runFor(300);
    await expect.poll(() => asked).toBe(1);
    // Under the wait between tries, nothing goes.
    for (let i = 0; i < 5; i++) await page.clock.runFor(300);
    expect(asked).toBe(1);
    const goOn = async () => {
      await page.clock.runFor(300);
      return asked;
    };
    await expect.poll(goOn).toBe(2);
    await expect(page.locator('[data-sonner-toast]')).toHaveCount(1);
    busy = false;
    await expect
      .poll(async () => {
        await goOn();
        return state.preview.scene;
      })
      .toBe('stats');
  });

  // Refused, the edit is let go, so another Take would air the shot that was
  // ready before it; with no answer it is kept, to take again.
  for (const [how, status, code, says] of [
    ['is refused', 422, 'VALIDATION_ERROR', /Preview is back to the shot/],
    [
      'may or may not have gone',
      409,
      'IDEMPOTENCY_OUTCOME_UNKNOWN',
      /Take again\.$/,
    ],
  ] as const) {
    test(`a Take whose preview ${how} airs nothing and says so, an Undo behind it takes nothing back, and a Hold still goes`, async ({
      page,
    }) => {
      const { state } = await open(page);
      // Something to undo: a shot taken over the board.
      await page.locator('[role="radio"][data-scene="blank"]').click();
      await page.getByTestId('take').click();
      await expect.poll(() => state.program.scene).toBe('blank');
      await expect(page.getByRole('button', { name: /Undo/ })).toBeEnabled();
      const before = state.moves.length;

      // The server holds its answer until let go, so the Undo and the Hold
      // wait behind the Take.
      let letGo = () => {};
      const held = new Promise<void>((resolve) => (letGo = resolve));
      await page.route(/\/contests\/1\/preview$/, async (route) => {
        await held;
        await route.fulfill({ status, json: { code, message: how } });
      });
      await page.clock.pauseAt(NOW + 60_000);
      await page.locator('[role="radio"][data-scene="board"]').click();
      await page.getByTestId('take').click();
      await page.getByRole('button', { name: /Undo/ }).click();
      await page.getByRole('button', { name: /Hold/ }).click();
      letGo();
      // Moves go one at a time in the order made, so Hold lands last.
      await expect.poll(() => state.moves.at(-1)?.action).toBe('hold');
      expect(state.moves.slice(before).map((m) => m.action)).toEqual(['hold']);
      expect(state.program.scene).toBe('blank');
      // A message shows on the page's timers.
      await page.clock.resume();
      const said = page.getByText(/^Take did not go:/);
      await expect(said).toHaveCount(1);
      await expect(said).toHaveText(says);

      // The Take is settled, so an Undo pressed now goes as normal.
      await page.getByRole('button', { name: /Undo/ }).click();
      await expect.poll(() => state.program.scene).toBe('board');
    });
  }

  test('a team’s row readies its card, and the filter finds it by school', async ({
    page,
  }) => {
    const { state } = await open(page);
    await page.locator('[role="radio"][data-scene="team"]').click();
    await expect(
      page.getByText('Pick a team in the standings: until then'),
    ).toBeVisible();
    await expect(
      pane(page, 'preview').locator('.scene.in .board'),
    ).toBeVisible();
    // `/` goes to the filter; Enter readies the best-ranked match.
    await page.locator('body').click({ position: { x: 5, y: 5 } });
    await page.keyboard.press('/');
    await page.clock.runFor(10);
    const filter = page.getByLabel('Filter teams');
    await expect(filter).toBeFocused();
    await filter.fill('Zhejiang');
    const standings = page.getByTestId('standings');
    await expect(standings.locator('tr[data-team]').first()).toContainText(
      '今天也要AC',
    );
    await page.keyboard.press('Enter');
    await expect(
      pane(page, 'preview').locator('.scene.in .tc .name'),
    ).toHaveText('今天也要AC');
    await expect(
      pane(page, 'preview').locator('.scene.in .tc img.photo'),
    ).toBeVisible();
    // Before Take, the director sees where the team stands.
    await expect(page.getByTestId('team-brief')).toContainText('#4');
    await page.getByTestId('take').click();
    await expect(
      pane(page, 'program').locator('.scene.in .tc .name'),
    ).toHaveText('今天也要AC');
    expect(state.program).toEqual({ scene: 'team', params: { team: 1003 } });
    await expect(standings.locator('tr[aria-current="true"]')).toContainText(
      '今天也要AC',
    );
  });

  test('a problem’s heading readies its stats, and a row’s board icon centres the board', async ({
    page,
  }) => {
    const { state } = await open(page);
    await page
      .getByRole('button', { name: 'Problem D stats to preview' })
      .click();
    await expect
      .poll(() => state.preview)
      .toEqual({ scene: 'stats', params: { problem: 'D' } });
    const row = page.getByTestId('standings').locator('tr[data-team]').nth(5);
    await row.hover();
    await row.getByRole('button', { name: /^Board around/ }).click();
    const team = Number(await row.getAttribute('data-team'));
    await expect
      .poll(() => state.preview)
      .toEqual({ scene: 'board', params: { around: team } });
    expect(state.moves.map((move) => move.action)).not.toContain('take');
  });

  test('a run readies its team’s card; only a first solve’s own button readies the first-solve card', async ({
    page,
  }) => {
    const { state } = await open(page, {
      routes: [['GET', at(`${FEED}/runs`), firstSolveOfC]],
    });
    await page.getByRole('tab', { name: 'Runs' }).click();
    const runs = page.getByRole('list', { name: 'Runs' });
    await runs.getByRole('button', { name: 'Show 今天也要AC on C' }).click();
    await expect
      .poll(() => state.preview)
      .toEqual({ scene: 'team', params: { team: 1003 } });
    await runs.getByRole('button', { name: 'First solve' }).click();
    await expect
      .poll(() => state.preview)
      .toEqual({ scene: 'first-solve', params: { problem: 'C' } });
  });

  test('a run pinned from the feed stays marked on the ticker until let go', async ({
    page,
  }) => {
    const { state } = await open(page);
    await page.getByRole('tab', { name: 'Runs' }).click();
    const list = page.getByRole('list', { name: 'Runs' });
    const feed = runs(false);
    const target = feed.runs[3]!;
    const pin = list.getByRole('button', {
      name: `Keep ${target.display_name} on ${target.label} on the ticker`,
    });
    await pin.click();
    await expect.poll(() => state.pinned_run).toBe(target.id);
    await expect(pin).toHaveAttribute('aria-pressed', 'true');
    await expect(pin).toHaveText('Pinned');
    // Both monitors mark the pinned run on the ticker.
    await expect(
      pane(page, 'program').locator('.scene.in .ticker .item.pinned'),
    ).toHaveCount(1);
    await pin.click();
    await expect.poll(() => state.pinned_run).toBe(null);
    await expect(
      pane(page, 'program').locator('.scene.in .ticker .item.pinned'),
    ).toHaveCount(0);
  });

  test('a pin on a run that left the feed is flagged and let go in one press', async ({
    page,
  }) => {
    const state = new FakeShow();
    state.pinned_run = 1;
    await open(page, { state });
    await page.getByRole('tab', { name: 'Runs' }).click();
    const gone = page.getByRole('status').filter({
      hasText: 'The pinned run is no longer in the feed',
    });
    await expect(gone).toBeVisible();
    await gone.getByRole('button', { name: 'Unpin' }).click();
    await expect.poll(() => state.pinned_run).toBe(null);
    await expect(gone).toHaveCount(0);
  });

  test('problem stats mark a problem, and pressing it again clears the mark', async ({
    page,
  }) => {
    await open(page);
    await page.locator('[role="radio"][data-scene="stats"]').click();
    const marks = page.getByRole('radiogroup', { name: 'Mark a problem' });
    await marks.getByRole('radio', { name: /^D/ }).click();
    await expect(
      pane(page, 'preview').locator('.scene.in .stats .row.featured .lbl'),
    ).toHaveText('D');
    await marks.getByRole('radio', { name: /^D/ }).click();
    await expect(
      pane(page, 'preview').locator('.scene.in .stats .row'),
    ).toHaveCount(13);
    await expect(
      pane(page, 'preview').locator('.scene.in .stats .row.featured'),
    ).toHaveCount(0);
  });

  test('the keys pick a scene, take and hold, but never while typing', async ({
    page,
  }) => {
    const { state } = await open(page);
    // The keys listen once the console has mounted; a key pressed before
    // that is not heard, so press until it is (picking a scene twice is
    // picking it once).
    await expect(async () => {
      await page.keyboard.press('Shift+8');
      await expect(
        page.locator('[role="radio"][data-scene="hold"]'),
      ).toHaveAttribute('aria-checked', 'true', { timeout: 1_000 });
    }).toPass();
    await page.getByLabel('Text').fill('Back in 5 minutes ');
    // A space typed in a field stays in it.
    expect(state.program.scene).toBe('board');
    await page.locator('body').click({ position: { x: 5, y: 5 } });
    await page.keyboard.press('Space');
    await expect(pane(page, 'program').locator('.bc-screen')).toHaveAttribute(
      'data-scene',
      'hold',
    );
    await page.keyboard.press('h');
    await expect(pane(page, 'program')).toContainText('Frame held');
    expect(state.held).toBe(true);
  });

  const RELAY_ROUTE: MockRoute = studio('GET /feeds', () =>
    feeds({
      relay_url: 'http://relay.test:8889',
      tokens_enforced: true,
    }),
  );
  /** Waits for the frames' way in to finish, so a screenshot shows them
      whole. */
  const settled = (page: Page) =>
    page.evaluate(() =>
      Promise.all(
        Array.from(document.querySelectorAll('.bc-screen .scene')).flatMap(
          (el) => el.getAnimations().map((a) => a.finished),
        ),
      ).then(() => document.fonts.ready),
    );

  for (const [locale, words] of [
    [
      'en',
      {
        label: 'Replay',
        wait: 'Ready in 5 s',
        ready: 'Ready to play',
        onAir: 'On air',
        monitor: 'Replay ready in 5 s',
      },
    ],
    [
      'zh-CN',
      {
        label: '回放',
        wait: '5 秒后可播',
        ready: '可以播放',
        onAir: '播出中',
        monitor: '回放 5 秒后开始',
      },
    ],
  ] as const) {
    test(`offers the replay of the last story on air, counts down to it, and R readies it (${locale})`, async ({
      page,
    }, info) => {
      await page.addInitScript((lang) => {
        if (lang !== 'en') localStorage.setItem('broccoli-locale', lang);
      }, locale);
      const state = new FakeShow();
      const team = board(false).rows[2]!;
      // The verdict was 3 s ago: the clip's end is recorded in 5 s.
      state.replayOffer = {
        team: team.user_id,
        verdict_at_ms: NOW - 3_000,
        why: { key: 'first-solve', team: team.user_id, problem: 'C' },
        ready_in_ms: 5_000,
        until_ms: NOW + 117_000,
      };
      await open(page, { state, routes: [RELAY_ROUTE] });
      const offer = page.getByTestId('replay-offer');
      await expect(offer).toContainText(words.label);
      await expect(offer).toContainText(team.display_name);
      await expect(page.getByTestId('replay-offer-state')).toHaveText(
        words.wait,
      );
      await settled(page);
      await page.screenshot({
        path: info.outputPath(`replay-wait-${locale}.png`),
      });
      await expect(async () => {
        await page.keyboard.press('r');
        await expect(
          pane(page, 'preview').locator('.bc-screen'),
        ).toHaveAttribute('data-scene', 'replay', { timeout: 1_000 });
      }).toPass();
      // Preview draws the team photo where the clip plays, under the mark.
      await expect(
        pane(page, 'preview').locator('.scene.in').getByTestId('replay-mark'),
      ).toBeVisible();
      await page.keyboard.press('Space');
      await expect(pane(page, 'program').locator('.bc-screen')).toHaveAttribute(
        'data-scene',
        'replay',
      );
      expect(state.program).toEqual({
        scene: 'replay',
        params: { team: team.user_id, verdict_at_ms: NOW - 3_000 },
      });
      await expect(page.getByTestId('replay-offer-state')).toHaveText(
        words.onAir,
      );
      // Program says the overlay waits for the clip, until it plays.
      await expect(page.getByTestId('replay-waiting')).toHaveText(
        words.monitor,
      );
      await settled(page);
      await page.screenshot({
        path: info.outputPath(`replay-on-air-${locale}.png`),
      });
    });

    test(`a replay whose clip is recorded says it is ready (${locale})`, async ({
      page,
    }, info) => {
      await page.addInitScript((lang) => {
        if (lang !== 'en') localStorage.setItem('broccoli-locale', lang);
      }, locale);
      const state = new FakeShow();
      const team = board(false).rows[2]!;
      state.replayOffer = {
        team: team.user_id,
        verdict_at_ms: NOW - 20_000,
        why: { key: 'new-leader', team: team.user_id },
        ready_in_ms: 0,
        until_ms: NOW + 100_000,
      };
      await open(page, { state, routes: [RELAY_ROUTE] });
      await expect(page.getByTestId('replay-offer-state')).toHaveText(
        words.ready,
      );
      await settled(page);
      await page.screenshot({
        path: info.outputPath(`replay-ready-${locale}.png`),
      });
    });
  }

  test('says why no replay is offered, and R readies nothing', async ({
    page,
  }) => {
    const state = new FakeShow();
    state.replayUnoffered = 'feed-dropped';
    await open(page, { state, routes: [RELAY_ROUTE] });
    const none = page.getByTestId('replay-unoffered');
    await expect(none).toContainText('Team webcam dropped around the verdict');
    await page.keyboard.press('r');
    await expect(page.getByTestId('replay-offer')).toHaveCount(0);
    await expect(pane(page, 'preview').locator('.bc-screen')).toHaveAttribute(
      'data-scene',
      'board',
    );
    state.replayUnoffered = 'no-story';
    state.version += 1;
    await expect(none).toContainText('No big story on air yet');
  });

  test('says nothing of replays without a relay', async ({ page }) => {
    const state = new FakeShow();
    state.replayUnoffered = 'not-recorded';
    await open(page, { state });
    await expect(pane(page, 'program').locator('.bc-screen')).toHaveAttribute(
      'data-scene',
      'board',
    );
    await expect(page.getByTestId('replay-unoffered')).toHaveCount(0);
  });

  test('a first solve the public board does not show yet is flagged', async ({
    page,
  }) => {
    await open(page, {
      routes: [
        [
          'GET',
          at(`${FEED}/board`),
          () => {
            const frozen = board(true);
            for (const row of frozen.rows) {
              const cell = row.cells[12];
              if (cell) cell.first_solve = false;
            }
            return frozen;
          },
        ],
      ],
    });
    await page.locator('[role="radio"][data-scene="first-solve"]').click();
    await page.getByRole('radio', { name: 'M', exact: true }).click();
    await expect(
      page.getByText('Not solved on the public board yet'),
    ).toBeVisible();
    // The preview keeps the board up rather than name a solve it cannot.
    await expect(
      pane(page, 'preview').locator('.scene.in .board'),
    ).toBeVisible();
  });

  test('lists the engine’s suggestions with why in a sentence, and one click readies it in preview', async ({
    page,
  }) => {
    const state = new FakeShow();
    state.suggestions.list = [FIRST_SOLVE_OF_C, NEW_LEADER];
    await open(page, { state });
    const list = page.getByRole('list', { name: 'Suggestions' });
    const first = list.getByRole('button').first();
    await expect(first).toContainText('今天也要AC solves C first');
    // Each suggestion names the shot it readies and its number key.
    await expect(first).toContainText('First solve');
    await expect(first.locator('kbd')).toHaveText('1');
    await expect(list.locator('li[data-stakes="high"]')).toHaveCount(1);
    await first.click();
    await expect
      .poll(() => state.preview)
      .toEqual({ scene: 'first-solve', params: { problem: 'C' } });
    // Taking it is the director's own move: a suggestion never goes on air.
    expect(state.moves.map((move) => move.action)).not.toContain('take');
  });

  test('a solve names its misses only from the fourth on, and a team at work names no result', async ({
    page,
  }) => {
    const solve = (team: number, misses: number): Suggestion => ({
      id: `solve:${team}:B`,
      shot: { scene: 'team', params: { team } },
      reason: { key: 'solve', team, problem: 'B', misses },
      stakes: 'high',
      expires_at_seconds: 99_999,
    });
    const state = new FakeShow();
    state.suggestions.list = [
      solve(1003, 4),
      solve(1001, 3),
      {
        id: 'working:1002:A:600',
        shot: { scene: 'team', params: { team: 1002 } },
        reason: { key: 'working', team: 1002, problem: 'A' },
        stakes: 'filler',
        expires_at_seconds: 99_999,
      },
    ];
    await open(page, { state });
    const rows = page
      .getByRole('list', { name: 'Suggestions' })
      .getByRole('button');
    await expect(rows.nth(0)).toContainText(
      '今天也要AC solves B after 4 misses',
    );
    await expect(rows.nth(1)).toContainText('solves B');
    await expect(rows.nth(1)).not.toContainText('misses');
    await expect(rows.nth(2)).toContainText(/ is working on A/);
  });

  test('a team suggestion says its feed plays the webcam alone while screens may not go on air', async ({
    page,
  }) => {
    const state = new FakeShow();
    state.suggestions.list = [NEW_LEADER];
    await open(page, {
      state,
      routes: [
        ['GET', at(`${FEED}/board`), () => board(true)],
        studio('GET /feeds', () =>
          feeds({
            relay_url: 'http://relay.test',
            tokens_enforced: true,
          }),
        ),
      ],
    });
    const row = page
      .getByRole('list', { name: 'Suggestions' })
      .getByRole('button')
      .first();
    await expect(row).toContainText('Team card, webcam only');
  });

  test('1 to 5 ready that suggestion in preview, Space takes it, and never while typing', async ({
    page,
  }) => {
    const state = new FakeShow();
    state.suggestions.list = [FIRST_SOLVE_OF_C, NEW_LEADER];
    await open(page, { state });
    const list = page.getByRole('list', { name: 'Suggestions' });
    await expect(list.getByRole('button')).toHaveCount(2);
    // The team search takes the focus: a 2 typed there stays in it.
    await page.keyboard.press('/');
    await page.clock.runFor(10);
    await page.keyboard.type('2');
    await expect(page.locator('input:focus')).toHaveValue('2');
    expect(state.preview).toEqual({ scene: 'board', params: {} });
    await page.locator('body').click({ position: { x: 5, y: 5 } });

    await page.keyboard.press('2');
    await expect
      .poll(() => state.preview)
      .toEqual({ scene: 'team', params: { team: 1001 } });
    // No third suggestion: 3 does nothing.
    await page.keyboard.press('3');
    await page.keyboard.press('1');
    await expect
      .poll(() => state.preview)
      .toEqual({ scene: 'first-solve', params: { problem: 'C' } });
    expect(state.moves.map((move) => move.action)).not.toContain('take');
    await page.keyboard.press('Space');
    await expect.poll(() => state.program.scene).toBe('first-solve');
  });

  test('without the engine it says suggestions are not running and links to setup', async ({
    page,
  }) => {
    const state = new FakeShow();
    state.suggestions.heard_ms_ago = null;
    await open(page, { state });
    const off = page.getByTestId('suggestions-off');
    await expect(off).toContainText('Suggestions are not running');
    await expect(off.getByRole('link')).toHaveAttribute(
      'href',
      /\/contests\/1\/studio\/setup/,
    );
    await expect(page.getByTestId('suggestions')).toHaveCount(0);
  });

  test('a list that stops arriving says so on its own timer, and comes back with the next post', async ({
    page,
  }) => {
    const state = new FakeShow();
    state.suggestions.list = [FIRST_SOLVE_OF_C];
    let down = false;
    await open(page, {
      state,
      before: (p) =>
        p.route(/\/contests\/1\/suggestions$/, (route) =>
          down
            ? route.fulfill({
                status: 503,
                json: { code: 'DATABASE_UNAVAILABLE', message: 'down' },
              })
            : route.fallback(),
        ),
    });
    const list = page.getByRole('list', { name: 'Suggestions' });
    await expect(list.getByRole('button')).toHaveCount(1);
    await expect(page.getByTestId('suggestions-stopped')).toHaveCount(0);

    // Reads fail: the page counts on from the last answer it read.
    down = true;
    await page.clock.runFor(10_000);
    await expect(page.getByTestId('suggestions-stopped')).toBeVisible();
    await expect(page.getByTestId('suggestions')).toHaveCount(0);

    // Failed reads back off, so the next one may be a while.
    down = false;
    await page.clock.runFor(30_000);
    await expect(list.getByRole('button')).toHaveCount(1);
    await expect(page.getByTestId('suggestions-stopped')).toHaveCount(0);

    // The server says the engine went quiet: stopped at once.
    state.suggestions = { heard_ms_ago: 9_000, stale: true, list: [] };
    await page.clock.runFor(5_000);
    await expect(page.getByTestId('suggestions-stopped')).toContainText(
      'Suggestions stopped updating',
    );
    // Past a minute it says about how many minutes, not a count of seconds.
    state.suggestions = { heard_ms_ago: 125_000, stale: true, list: [] };
    await page.clock.runFor(5_000);
    await expect(page.getByTestId('suggestions-stopped')).toContainText(
      'Suggestions stopped updating about 2 min ago.',
    );
  });

  test('each slate is a card that draws it, one press readies it, and one on air with a later save offers to update it', async ({
    page,
  }) => {
    const state = new FakeShow();
    state.slates = [
      { id: 4, name: 'Opening', version: 3 },
      { id: 5, name: 'Lunch break', version: 1 },
    ];
    await open(page, { state });
    // No separate slate scene: the cards are the slates, each drawn, in
    // their own tab beside the composer.
    await expect(
      page.locator('[role="radio"][data-scene="slate"]'),
    ).toHaveCount(0);
    await page.getByTestId('open-slates').click();
    const cards = page.getByTestId('slate-cards');
    await expect(cards.locator('[data-slate="5"] .bc-slate')).toContainText(
      'Lunch break v1',
    );
    await expect(cards.getByTestId('slate-cards-edit')).toHaveText(
      'Edit slates',
    );
    await cards.getByRole('radio', { name: 'Opening' }).click();
    await expect(
      pane(page, 'preview').locator('.scene.in > .bc-slate'),
    ).toContainText('Opening v3');
    await expect
      .poll(() => state.preview)
      .toEqual({
        scene: 'slate',
        params: { slate: 4, version: 3 },
      });
    await expect(page.getByTestId('open-slates')).toHaveAttribute(
      'aria-pressed',
      'true',
    );
    await page.getByTestId('take').click();
    await expect(
      pane(page, 'program').locator('.scene.in > .bc-slate'),
    ).toContainText('Opening v3');
    await expect(page.getByTestId('slate-not-on-air')).toHaveCount(0);
    // A save in the editor: the program keeps the version taken.
    state.slates[0]!.version = 4;
    await expect(page.getByTestId('slate-not-on-air')).toBeVisible({
      timeout: 10_000,
    });
    await expect(
      pane(page, 'program').locator('.scene.in > .bc-slate'),
    ).toContainText('Opening v3');
    // Preview draws the latest save, and says it is not on air.
    await expect(
      pane(page, 'preview').locator('.scene.in > .bc-slate'),
    ).toContainText('Opening v4');
    await expect(page.getByTestId('preview-latest-save')).toBeVisible();
    await page.getByTestId('slate-update-on-air').click();
    await expect(
      pane(page, 'program').locator('.scene.in > .bc-slate'),
    ).toContainText('Opening v4');
    await expect(page.getByTestId('slate-not-on-air')).toHaveCount(0);
    await expect(page.getByTestId('preview-latest-save')).toHaveCount(0);
    expect(state.moves.map((m) => m.action).at(-1)).toBe('update-on-air');
  });

  test('slate cards show a few rows, the one in preview among them, and the rest open behind a count', async ({
    page,
  }, info) => {
    const state = new FakeShow();
    state.slates = Array.from({ length: 20 }, (_, i) => ({
      id: i + 1,
      name: `Slate ${i + 1}`,
      version: 1,
    }));
    // The slate in preview sits past the first rows.
    state.preview = { scene: 'slate', params: { slate: 18, version: 1 } };
    await open(page, { state });
    await page.getByRole('tab', { name: 'Slates' }).click();
    const cards = page.getByTestId('slate-cards');
    // Two across, four rows: six slates, the count, the editor's card.
    await expect(cards.getByRole('radio')).toHaveCount(6);
    await expect(cards.getByRole('radio', { name: 'Slate 18' })).toBeVisible();
    await expect(cards.getByRole('radio', { name: 'Slate 6' })).toHaveCount(0);
    const more = cards.getByTestId('slate-cards-more');
    await expect(more).toHaveText('14 more');
    const rows = await cards.evaluate(
      (el) => getComputedStyle(el).gridTemplateRows.split(' ').length,
    );
    expect(rows).toBe(4);
    await page.screenshot({ path: info.outputPath('slate-cards.png') });
    await more.click();
    await expect(cards.getByRole('radio')).toHaveCount(20);
    await expect(more).toHaveText('Show fewer');
    await more.click();
    await expect(cards.getByRole('radio')).toHaveCount(6);
  });

  test('on a laptop screen the standings keep their rows, and stay put as the scene changes', async ({
    page,
  }) => {
    await open(page);
    await page.setViewportSize({ width: 1440, height: 900 });
    const table = page.getByTestId('standings');
    const visibleRows = () =>
      table.locator('tbody tr').evaluateAll((rows) => {
        // Before the board's first answer there are no rows to count.
        const scroller = rows[0]?.closest('.overflow-auto');
        if (!scroller) return 0;
        const list = scroller.getBoundingClientRect();
        return rows.filter((row) => {
          const box = row.getBoundingClientRect();
          return box.top >= list.top && box.bottom <= list.bottom;
        }).length;
      });
    await expect.poll(visibleRows).toBeGreaterThanOrEqual(13);
    const top = async () => (await table.boundingBox())!.y;
    const before = await top();
    // Each scene has its own fields; none of them moves the standings.
    for (const scene of ['split', 'lower-third', 'first-solve', 'team']) {
      await page.locator(`[role="radio"][data-scene="${scene}"]`).click();
      expect(await top()).toBe(before);
    }
  });

  test('a lower third and a notice saved once are picked with a click', async ({
    page,
  }) => {
    const state = new FakeShow();
    state.presets.notices = ['Lunch is served'];
    await open(page, { state });
    await page.locator('[role="radio"][data-scene="lower-third"]').click();
    await page.getByLabel('Name').fill('Li Hua');
    await page.getByLabel('Role').fill('Head judge');
    await page
      .getByRole('button', { name: 'Save', exact: true })
      .first()
      .click();
    await expect
      .poll(() => state.presets.lower_thirds)
      .toEqual([{ name: 'Li Hua', role: 'Head judge' }]);

    // Another shot, then back: the saved lower third is one click.
    await page.locator('[role="radio"][data-scene="lower-third"]').click();
    await page
      .getByRole('button', { name: 'Li Hua · Head judge', exact: true })
      .click();
    await expect(pane(page, 'preview').locator('.scene.in .l3')).toContainText(
      'Li Hua',
    );
    await page
      .getByRole('button', { name: 'Lunch is served', exact: true })
      .click();
    await expect(page.getByLabel('Notice on the bar')).toHaveValue(
      'Lunch is served',
    );

    await page
      .getByRole('button', { name: 'Forget “Lunch is served”' })
      .click();
    await expect.poll(() => state.presets.notices).toEqual([]);
    // It is forgotten for every console, so one press brings it back.
    await page
      .getByRole('listitem')
      .filter({ hasText: 'Forgot “Lunch is served”' })
      .getByRole('button', { name: 'Undo' })
      .click();
    await expect.poll(() => state.presets.notices).toEqual(['Lunch is served']);
    expect(state.moves.map((move) => move.action)).not.toContain('take');
  });

  test('a preset saved here keeps what another console saved since', async ({
    page,
  }) => {
    const state = new FakeShow();
    state.presets = {
      version: 4,
      lower_thirds: [],
      notices: ['Lunch is served', 'Doors close at nine'],
    };
    await open(page, { state });
    await page.locator('[role="radio"][data-scene="board"]').click();
    await expect(
      page.getByRole('button', { name: 'Lunch is served', exact: true }),
    ).toBeVisible();
    // Another console forgets one notice and saves a lower third.
    state.presets = {
      version: 6,
      lower_thirds: [{ name: 'Wang Fang', role: 'Host' }],
      notices: ['Lunch is served'],
    };
    await page.getByLabel('Notice on the bar').fill('Ten minutes left');
    await page.getByRole('button', { name: 'Save', exact: true }).click();
    await expect
      .poll(() => state.presets)
      .toEqual({
        version: 7,
        lower_thirds: [{ name: 'Wang Fang', role: 'Host' }],
        notices: ['Lunch is served', 'Ten minutes left'],
      });
    // This console now shows the list as it is.
    await expect(
      page.getByRole('button', { name: 'Doors close at nine', exact: true }),
    ).toHaveCount(0);
  });

  test('the board scene pages from the foot of the standings', async ({
    page,
  }) => {
    await open(page);
    await page.locator('[role="radio"][data-scene="board"]').click();
    const standings = page.getByTestId('standings');
    const pager = page.getByRole('navigation', { name: 'Pagination' });
    await expect(pager).toContainText('On the board: 1–13 of');
    await pager.getByRole('button', { name: 'Next page' }).click();
    await expect(pager).toContainText('On the board: 14–26 of');
    await expect(
      pane(page, 'preview')
        .locator('.board .row:not([aria-hidden]) .rank')
        .first(),
    ).toHaveText('14');
    // The rows on the board are the ones marked in the standings.
    await expect(standings.locator('tbody tr.bg-emerald-500\\/10')).toHaveCount(
      13,
    );
  });

  test('long team names and 26 problems keep the standings readable', async ({
    page,
  }) => {
    await open(page, {
      routes: [['GET', /board$/, () => board(false, { extreme: true })]],
    });
    const name = page
      .getByTestId('standings')
      .locator('tbody tr')
      .first()
      .locator('td')
      .nth(1);
    expect((await name.boundingBox())!.width).toBeGreaterThanOrEqual(200);
  });

  test('a scored contest speaks in points, and a held run says only that it was submitted', async ({
    page,
  }) => {
    const held = runs(true);
    const team = held.runs[0]!.user_id;
    await open(page, {
      routes: [
        ['GET', at(`${FEED}/board`), () => board(true, { scored: true })],
        ['GET', at(`${FEED}/runs`), () => held],
      ],
    });
    const standings = page.getByTestId('standings');
    await expect(
      standings.getByRole('columnheader', { name: 'Score' }),
    ).toBeVisible();
    await expect(
      standings.getByRole('columnheader', { name: 'Time' }),
    ).toHaveCount(0);
    await standings.locator(`tr[data-team="${team}"]`).click();
    const brief = page.getByTestId('team-brief');
    await expect(brief).toContainText('pts');
    await expect(brief).not.toContainText('solved');
    await expect(brief).not.toContainText(' min');
    // Results held back by the freeze are never "judging".
    await expect(brief).toContainText('Submitted');
    await expect(brief).not.toContainText('Judging');
  });

  test('a silent or behind overlay is impossible to miss, and pages the stream does not draw raise no alarm', async ({
    page,
  }) => {
    const forgotten: string[] = [];
    await open(page, {
      sources: [
        source('program@obs-main', 'live'),
        source('program@obs-backup', 'silent'),
        source('program@obs-cam', 'behind'),
        { ...source('mc@desk', 'silent'), kind: 'mc' },
        { ...source('dock@old', 'silent'), kind: 'dock' },
      ],
      routes: [
        [
          'DELETE',
          /^\/contests\/1\/broadcast\/sources\/dock%40old$/,
          () => {
            forgotten.push('dock@old');
            return new ErrorReply(204);
          },
        ],
      ],
    });
    const cell = page.getByTestId('sources-cell');
    await expect(cell).toHaveAttribute('data-tone', 'alarm');
    await expect(cell).toContainText('1 silent · 1 behind');
    await page.getByRole('tab', { name: 'Overlays' }).click();
    const rows = page.locator('[data-standing]');
    await expect(rows.first()).toContainText('program@obs-backup');
    await expect(rows.nth(1)).toContainText('Behind 7s');
    const others = page.getByRole('list', { name: 'Other pages' });
    await expect(others.getByRole('listitem')).toHaveCount(2);
    await expect(others).toContainText('MC tablet');
    await others.getByRole('button', { name: 'Forget dock@old' }).click();
    await expect.poll(() => forgotten).toEqual(['dock@old']);
  });

  test('two consoles on one show follow each other without sending preview back', async ({
    page,
  }) => {
    const { state } = await open(page);
    const other = await page.context().newPage();
    await open(other, { state });
    await page.locator('[role="radio"][data-scene="lower-third"]').click();
    await page.getByLabel('Name').fill('Li Hua');
    await expect(pane(other, 'preview').locator('.scene.in .l3')).toContainText(
      'Li Hua',
    );
    await expect(
      other.locator('[role="radio"][data-scene="lower-third"]'),
    ).toHaveAttribute('aria-checked', 'true');
    const settled = state.moves.length;
    // Each console reads the show again, more than once: a console that
    // sent preview back would have by then.
    await showReads(page, 3);
    await showReads(other, 3);
    expect(state.moves.slice(settled)).toEqual([]);
    expect(state.preview).toEqual({
      scene: 'lower-third',
      params: { name: 'Li Hua' },
    });
  });

  test('a preview another console set names who set it', async ({ page }) => {
    const { state } = await open(page);
    const setBy = page.getByTestId('preview-set-by');
    // This console's own edit says nothing.
    await page.locator('[role="radio"][data-scene="hold"]').click();
    await expect.poll(() => state.preview.scene).toBe('hold');
    await showReads(page, 2);
    await expect(setBy).toHaveCount(0);
    state.by = 'lee';
    state.preview = { scene: 'paused', params: {} };
    state.version += 1;
    await expect(setBy).toHaveText('Preview set by lee');
    await expect(pane(page, 'preview').locator('.bc-screen')).toHaveAttribute(
      'data-scene',
      'paused',
    );
  });

  test('a Take the server never answers is told once, and the Takes pressed behind it never air', async ({
    page,
  }) => {
    const { state } = await open(page);
    await page.locator('[role="radio"][data-scene="hold"]').click();
    await expect.poll(() => state.preview.scene).toBe('hold');
    let asked = 0;
    await page.route(/\/contests\/1\/take$/, () => {
      asked += 1;
    });
    const take = page.getByTestId('take');
    await take.click();
    await expect(take).toContainText('Taking…');
    await take.click();
    await take.click();
    await page.clock.runFor(6_000);
    await expect(
      page.getByText('No answer from the server. Check Program'),
    ).toHaveCount(1);
    await expect(take).toContainText('Take');
    await expect(take).not.toContainText('Taking…');
    expect(asked).toBe(1);
    expect(state.program.scene).toBe('board');
    await page.unrouteAll({ behavior: 'ignoreErrors' });
  });

  test('a scene’s key and a suggestion keep the notice on the bar, as a click does', async ({
    page,
  }) => {
    const state = new FakeShow();
    state.suggestions.list = [NEW_LEADER];
    await open(page, { state });
    const notice = page.getByLabel('Notice on the bar');
    await notice.fill('Lunch at noon');
    // Enter leaves the field, so the keys direct again.
    await notice.press('Enter');
    await page.keyboard.press('Shift+4');
    await expect
      .poll(() => state.preview)
      .toEqual({ scene: 'stats', params: { notice: 'Lunch at noon' } });
    await page.keyboard.press('1');
    await expect
      .poll(() => state.preview)
      .toEqual({
        scene: 'team',
        params: { team: 1001, notice: 'Lunch at noon' },
      });
  });

  test('a team’s brief reads its own runs, and names no place before its first result', async ({
    page,
  }) => {
    const rows = board(false).rows;
    const team = rows[30]!;
    const fresh = rows[31]!;
    const { user_id, username, display_name } = team;
    await open(page, {
      routes: [
        [
          'GET',
          at(`${FEED}/board`),
          () => ({
            ...board(false),
            // Every team level at nothing shares the first place.
            rows: rows.map((row) =>
              row === fresh
                ? { ...row, rank: 1, solved: 0, penalty_minutes: 0 }
                : row,
            ),
          }),
        ],
        [
          'GET',
          at(`${FEED}/runs`),
          (url) => {
            const all = runs(false);
            // The contest's latest runs hold none of the team's.
            const others = all.runs.filter((run) => run.user_id !== user_id);
            if (url.searchParams.get('user_id') !== String(user_id)) {
              return { ...all, runs: others };
            }
            return {
              ...all,
              runs: [
                {
                  ...others[1]!,
                  id: 7,
                  user_id,
                  username,
                  display_name,
                  label: 'K',
                  contest_seconds: 60 * 25,
                },
              ],
            };
          },
        ],
      ],
    });
    const standings = page.getByTestId('standings');
    const brief = page.getByTestId('team-brief');
    await standings.locator(`tr[data-team="${user_id}"]`).click();
    await expect(brief).toContainText('K 0:25');
    await standings.locator(`tr[data-team="${fresh.user_id}"]`).click();
    await expect(brief).toContainText('Nothing scored yet');
    await expect(brief).not.toContainText('#1 ');
  });

  test('the log names what each move showed, and leaves Preview edits out until asked', async ({
    page,
  }) => {
    const entry = (id: number, action: string, shot: Shot) => ({
      id,
      version: id,
      action,
      shot,
      held: false,
      at_ms: NOW - 1_000,
      by: 'admin',
      note: null,
    });
    await open(page, {
      routes: [
        studio('GET /log', (url) => ({
          entries: [
            ...(url.searchParams.get('previews') === 'false'
              ? []
              : [
                  entry(3, 'preview', {
                    scene: 'first-solve',
                    params: { problem: 'C' },
                  }),
                ]),
            entry(2, 'take', { scene: 'team', params: { team: 1003 } }),
          ],
        })),
      ],
    });
    await page.getByRole('tab', { name: 'Log' }).click();
    const rows = page.getByTestId('show-log').getByRole('listitem');
    await expect(rows).toHaveCount(1);
    await expect(rows.first()).toContainText('Team card · 今天也要AC');
    await page.getByTestId('log-previews').click();
    await expect(rows).toHaveCount(2);
    await expect(rows.first()).toContainText('First solve · C');
  });

  test('Space is one Take, wherever the focus is and however long it is held', async ({
    page,
  }) => {
    const { state } = await open(page);
    const onAir = () =>
      state.moves.map((m) => m.action).filter((a) => a !== 'preview');
    await page.locator('[role="radio"][data-scene="hold"]').click();
    await page.locator('body').click({ position: { x: 5, y: 5 } });
    await page.keyboard.press('Space');
    await expect.poll(onAir).toEqual(['take']);
    // Focus left on Undo after a click: Space takes, it never also undoes.
    await page.getByRole('button', { name: /Undo/ }).click();
    await expect.poll(onAir).toEqual(['take', 'undo']);
    await page.keyboard.press('Space');
    await expect.poll(onAir).toEqual(['take', 'undo', 'take']);
    // A held Space repeats keydown: still one Take.
    await page.keyboard.down('Space');
    await page.keyboard.down('Space');
    await page.keyboard.down('Space');
    await page.keyboard.up('Space');
    await expect.poll(onAir).toEqual(['take', 'undo', 'take', 'take']);
    await showReads(page, 2);
    expect(onAir()).toEqual(['take', 'undo', 'take', 'take']);
  });

  test('a preview already on air says so', async ({ page }) => {
    await open(page);
    await expect(page.getByTestId('preview-on-program')).toBeVisible();
    await page.locator('[role="radio"][data-scene="blank"]').click();
    await expect(page.getByTestId('preview-on-program')).toHaveCount(0);
  });

  test('the ceremony is offered only where the contest serves one', async ({
    page,
  }) => {
    await open(page);
    const scenes = page.getByRole('radiogroup', { name: 'Scene' });
    await expect(scenes.getByRole('radio', { name: /Ceremony/ })).toBeVisible();
  });

  test('a contest without a ceremony never offers its scene', async ({
    page,
  }) => {
    await open(page, {
      routes: [
        [
          'GET',
          at(`${FEED}/ceremony`),
          () => new ErrorReply(404, { code: 'NOT_FOUND', message: '' }),
        ],
      ],
    });
    const scenes = page.getByRole('radiogroup', { name: 'Scene' });
    await expect(scenes.getByRole('radio', { name: /Board/ })).toBeVisible();
    await expect(scenes.getByRole('radio', { name: /Ceremony/ })).toHaveCount(
      0,
    );
  });

  test('the split takes the top teams in one press, and a row in the standings adds or removes a team', async ({
    page,
  }) => {
    const { state } = await open(page);
    const rows = board(false).rows;
    await page.locator('[role="radio"][data-scene="split"]').click();
    await expect(
      page.getByText('Tap teams in the standings to add or remove them.'),
    ).toBeVisible();
    await page.getByRole('button', { name: 'Top 4' }).click();
    const preview = pane(page, 'preview');
    await expect(preview.locator('.split.n4 .feed')).toHaveCount(4);
    // A fifth team takes the split to eight slots.
    const standings = page.getByTestId('standings');
    await standings.locator(`tr[data-team="${rows[6]!.user_id}"]`).click();
    await expect(preview.locator('.split.n8 .feed')).toHaveCount(8);
    const chosen = page.getByRole('list', { name: 'Teams in the split' });
    await expect(chosen.getByRole('button')).toHaveCount(5);
    // The same row again takes the team out.
    await standings.locator(`tr[data-team="${rows[6]!.user_id}"]`).click();
    await chosen
      .getByRole('button', {
        name: `Remove ${rows[0]!.display_name} from the split`,
      })
      .click();
    await expect
      .poll(() => state.preview)
      .toEqual({
        scene: 'split',
        params: { teams: rows.slice(1, 4).map((row) => row.user_id) },
      });
    const rotate = page.getByRole('button', { name: 'Rotate, 8 at a time' });
    await rotate.click();
    await expect(rotate).toHaveAttribute('aria-pressed', 'true');
    await expect(
      page.getByText('Steps down the board 8 teams at a time'),
    ).toBeVisible();
    await expect(preview.locator('.split.n8 .plate')).toHaveCount(8);
    await expect
      .poll(() => state.preview)
      .toEqual({ scene: 'split', params: { rotate: 8 } });
  });

  test('an edit that takes back one still being sent to preview stays, never replaced by the answer', async ({
    page,
  }) => {
    const { state } = await open(page);
    const rows = board(false).rows;
    await page.locator('[role="radio"][data-scene="split"]').click();
    await page.getByRole('button', { name: 'Top 4' }).click();
    const top = rows.slice(0, 4).map((row) => row.user_id);
    await expect
      .poll(() => state.preview)
      .toEqual({ scene: 'split', params: { teams: top } });
    // The server holds its answers until let go.
    let letGo = () => {};
    const held = new Promise<void>((resolve) => (letGo = resolve));
    let asked = 0;
    await page.route(/\/contests\/1\/preview$/, async (route) => {
      asked += 1;
      await held;
      await route.fallback();
    });
    const standings = page.getByTestId('standings');
    const chosen = page.getByRole('list', { name: 'Teams in the split' });
    const team = standings.locator(`tr[data-team="${rows[6]!.user_id}"]`);
    const before = state.moves.length;
    await team.click();
    await expect.poll(() => asked).toBe(1);
    // Taken back while the add is on its way: the same as preview was.
    await team.click();
    await expect(chosen.getByRole('button')).toHaveCount(4);
    letGo();
    // The add lands first; what follows takes it back.
    await expect.poll(() => state.moves.length).toBeGreaterThan(before);
    await expect
      .poll(() => state.preview)
      .toEqual({ scene: 'split', params: { teams: top } });
    await expect(chosen.getByRole('button')).toHaveCount(4);
    await expect(
      chosen.getByRole('button', {
        name: `Remove ${rows[6]!.display_name} from the split`,
      }),
    ).toHaveCount(0);
  });

  test('with a relay, the team focus offers its screen or its webcam as the big picture', async ({
    page,
  }) => {
    const { state } = await open(page, {
      routes: [
        studio('GET /feeds', () =>
          feeds({
            relay_url: 'http://relay.test',
            tokens_enforced: true,
          }),
        ),
      ],
      before: (page) =>
        page.route('http://relay.test/**', (route) =>
          route.fulfill({ status: 503 }),
        ),
    });
    const team = board(false).rows[2]!;
    await page.locator('[role="radio"][data-scene="team"]').click();
    await page
      .getByTestId('standings')
      .locator(`tr[data-team="${team.user_id}"]`)
      .click();
    const view = page.getByRole('radiogroup', { name: 'Big picture' });
    await expect(view.getByRole('radio', { name: 'Screen' })).toHaveAttribute(
      'aria-checked',
      'true',
    );
    await view.getByRole('radio', { name: 'Webcam' }).click();
    await expect
      .poll(() => state.preview)
      .toEqual({ scene: 'team', params: { team: team.user_id, view: 'cam' } });
    await expect(
      pane(page, 'preview').locator('.scene.in .focusbar .name'),
    ).toHaveText(team.display_name);
  });

  test('with a relay, a split can show each screen with its webcam in the corner', async ({
    page,
  }) => {
    const { state } = await open(page, {
      routes: [
        studio('GET /feeds', () =>
          feeds({
            relay_url: 'http://relay.test',
            tokens_enforced: true,
          }),
        ),
      ],
      before: (page) =>
        page.route('http://relay.test/**', (route) =>
          route.fulfill({ status: 503 }),
        ),
    });
    await page.locator('[role="radio"][data-scene="split"]').click();
    const view = page.getByRole('radiogroup', { name: 'Each slot shows' });
    await expect(
      view.getByRole('radio', { name: 'Screen', exact: true }),
    ).toHaveAttribute('aria-checked', 'true');
    await page.getByRole('button', { name: 'Top 4' }).click();
    await view.getByRole('radio', { name: 'Screen + webcam' }).click();
    await expect.poll(() => state.preview.params.view).toBe('both');
  });

  test('while results are held, the preview and program panes play webcams for a focus and a split that ask for screens', async ({
    page,
  }) => {
    const relay = 'http://relay.test:8889';
    const rows = board(true).rows;
    const state = new FakeShow();
    state.preview = {
      scene: 'team',
      params: { team: rows[0]!.user_id, view: 'screen' },
    };
    state.program = {
      scene: 'split',
      params: { teams: rows.slice(4, 8).map((r) => r.user_id), view: 'screen' },
    };
    let offers: { path: string }[] = [];
    await open(page, {
      state,
      routes: [
        ['GET', at(`${FEED}/board`), () => board(true)],
        studio('GET /feeds', () =>
          feeds({
            relay_url: relay,
            tokens_enforced: true,
          }),
        ),
      ],
      before: async (p) => {
        offers = await serveRelay(p, relay, KEY);
      },
    });
    await expect(
      pane(page, 'program').locator('.scene.in .split .feed'),
    ).toHaveCount(4);
    // The wall's small copies are for staff here, never on air.
    const onAir = () =>
      offers.map((o) => o.path).filter((path) => !path.includes('-thumb/'));
    await expect.poll(() => new Set(onAir()).size).toBe(5);
    expect(onAir().every((path) => path.endsWith('/cam/whep'))).toBe(true);
  });

  test('without a relay, the team focus offers no big picture', async ({
    page,
  }) => {
    await open(page);
    await page.locator('[role="radio"][data-scene="team"]').click();
    await expect(page.getByText('Pick a team in the standings')).toBeVisible();
    await expect(
      page.getByRole('radiogroup', { name: 'Big picture' }),
    ).toHaveCount(0);
  });
});

test.describe('danmaku', () => {
  const said = '<b>AC</b> 冲!';
  const on = (messages = [{ msg_id: 'm1', uname: '小明', text: said }]) =>
    danmaku({
      enabled: true,
      has_token: true,
      agent: { connected: true, room_id: 7, anchor: 'THU 直播', error: null },
      seen_at_ms: NOW,
      messages: messages.map((m) => ({ ...m, received_at_ms: NOW })),
    });
  const chat = { msg_id: 'm1', name: '小明', text: said };

  test('off, the console shows nothing of it', async ({ page }) => {
    await open(page);
    await expect(page.getByRole('tab', { name: 'Danmaku' })).toHaveCount(0);
  });

  test('one click readies a danmaku in preview, Take airs it as text, and it comes off by hand', async ({
    page,
  }) => {
    const { state } = await open(page, {
      routes: [studio('GET /danmaku', () => on())],
      before: (page) =>
        page.route(
          /\/api\/v1\/p\/studio\/api\/plugins\/studio\/contests\/1\/danmaku\/(preview|off)$/,
          (route, request) => {
            const action = new URL(request.url()).pathname.split('/').pop()!;
            const body = request.postDataJSON() as { version: number };
            state.moves.push({
              action: `chat-${action}`,
              version: body.version,
            });
            state.version += 1;
            const strip = (shot: Shot) => {
              const { chat: _chat, ...params } = shot.params;
              return { ...shot, params };
            };
            if (action === 'preview') {
              // The server copies the stored danmaku over the shot on air.
              state.preview = {
                ...state.program,
                params: { ...strip(state.program).params, chat },
              };
            } else {
              state.program = strip(state.program);
              state.preview = strip(state.preview);
            }
            return route.fulfill({ json: state.body() });
          },
        ),
    });
    await page.getByRole('tab', { name: 'Danmaku' }).click();
    const panel = page.getByTestId('danmaku-panel');
    await expect(panel.getByTestId('danmaku-state')).toHaveText(
      'Live in the room',
    );
    await panel.getByRole('button', { name: '小明' }).click();
    // In preview first, as plain text: markup reads as written.
    const previewChat = pane(page, 'preview').locator('.layer.in .chat');
    await expect(previewChat.locator('.said')).toHaveText(said);
    await expect(previewChat.locator('.name')).toHaveText('小明');
    await expect(pane(page, 'program').locator('.layer.in .chat')).toHaveCount(
      0,
    );
    await page.getByTestId('take').click();
    await expect(
      pane(page, 'program').locator('.layer.in .chat .said'),
    ).toHaveText(said);
    expect(state.moves.map((m) => m.action).slice(-2)).toEqual([
      'chat-preview',
      'take',
    ]);
    await panel
      .getByTestId('danmaku-on-air')
      .getByRole('button', { name: 'Take off' })
      .click();
    await expect(pane(page, 'program').locator('.layer.in .chat')).toHaveCount(
      0,
    );
    expect(state.moves.at(-1)?.action).toBe('chat-off');
  });

  test('a danmaku leaves the air by itself twelve seconds after it was taken', async ({
    page,
  }) => {
    const state = new FakeShow();
    state.program = { scene: 'board', params: { chat } };
    state.preview = { scene: 'board', params: { chat } };
    state.onAirAt = NOW - 13_000;
    await open(page, { state, routes: [studio('GET /danmaku', () => on())] });
    await expect(
      pane(page, 'preview').locator('.layer.in .chat'),
    ).toBeVisible();
    await expect(
      pane(page, 'program').locator('.scene.in .board'),
    ).toBeVisible();
    await expect(pane(page, 'program').locator('.layer.in .chat')).toHaveCount(
      0,
    );
    // The panel offers no way to take off what is no longer on air.
    await page.getByRole('tab', { name: 'Danmaku' }).click();
    await expect(page.getByTestId('danmaku-panel')).toBeVisible();
    await expect(page.getByTestId('danmaku-on-air')).toHaveCount(0);
  });

  test('an agent that went silent or failed says so in the console', async ({
    page,
  }) => {
    await open(page, {
      routes: [
        studio('GET /danmaku', () => ({
          ...on([]),
          agent: {
            connected: false,
            room_id: null,
            anchor: null,
            error: 'Bilibili does not take the 身份码 (7007)',
          },
        })),
      ],
    });
    await page.getByRole('tab', { name: 'Danmaku' }).click();
    await expect(page.getByTestId('danmaku-state')).toHaveText(
      'Not connected · Bilibili does not take the 身份码 (7007)',
    );
    await expect(page.getByTestId('danmaku-panel')).toContainText(
      'No danmaku yet.',
    );
  });
});

test('the log downloads as one CSV of moves and openings of recordings, oldest first', async ({
  page,
}) => {
  await open(page, {
    routes: [
      studio('GET /log/export', () => ({
        moves: [
          {
            action: 'take',
            shot: { scene: 'board', params: {} },
            held: false,
            at: '2026-06-01T09:00:00.000Z',
            by: 'admin',
            note: null,
          },
        ],
        playbacks: [
          {
            user_id: 1001,
            username: 'team1',
            display_name: '=炸鸡块, 不加辣',
            viewer: 'dana',
            at: '2026-06-01T09:02:00.000Z',
          },
        ],
        suggestions: [],
        truncated: false,
      })),
    ],
  });
  await page.getByRole('tab', { name: 'Log' }).click();
  const [download] = await Promise.all([
    page.waitForEvent('download'),
    page.getByTestId('log-export').click(),
  ]);
  expect(download.suggestedFilename()).toBe('studio-log-contest-1.csv');
  const text = readFileSync(await download.path(), 'utf8');
  expect(text.charCodeAt(0)).toBe(0xfeff);
  expect(text.slice(1).trimEnd().split('\r\n')).toEqual([
    'Time (UTC),Kind,Action,What,Team,By',
    '2026-06-01T09:00:00.000Z,Show,Take,Board,,admin',
    `2026-06-01T09:02:00.000Z,Recordings,Opened recordings,,"'=炸鸡块, 不加辣",dana`,
  ]);
  await expect(page.getByTestId('log-export-said')).toHaveCount(0);
});

test('a log that cannot be downloaded says why in plain words', async ({
  page,
}) => {
  await open(page);
  await page.route(/\/contests\/1\/log\/export$/, (route) =>
    route.fulfill({
      status: 403,
      json: { code: 'PERMISSION_DENIED', message: 'raw server text' },
    }),
  );
  await page.getByRole('tab', { name: 'Log' }).click();
  await page.getByTestId('log-export').click();
  const said = page.getByTestId('log-export-said');
  await expect(said).toHaveText(/\S/);
  await expect(said).not.toContainText('raw server text');
});

test.describe('Auto', () => {
  test.skip(
    ({ viewport }) => (viewport?.width ?? 0) < 1000,
    'a desk at laptop width',
  );

  test('the server cuts once it is on; the console says why, and Pin and Undo are at hand', async ({
    page,
  }) => {
    const state = new FakeShow();
    state.suggestions.list = [FIRST_SOLVE_OF_C];
    await open(page, {
      state,
      routes: [['GET', at(`${FEED}/runs`), firstSolveOfC]],
    });
    await page.getByTestId('auto-cut').click();
    await expect(page.getByTestId('auto-cut-state')).toHaveText(
      'On, turned on by admin',
    );
    expect(state.autoMoves.find((m) => m.action === 'on')!.body).toEqual({
      version: 1,
    });
    // The next post of the suggestions makes the cut, on the server.
    state.previous = state.program;
    state.program = { scene: 'first-solve', params: { problem: 'C' } };
    state.onAirAt = Date.now();
    state.version += 1;
    state.auto = {
      ...state.auto,
      own: state.program,
      last: {
        kind: 'cut',
        why: { key: 'first-solve', team: 1003, problem: 'C' },
        at_ms: Date.now(),
      },
    };
    const banner = page.getByTestId('auto-banner');
    await expect(banner).toContainText('Auto: 今天也要AC solves C first');
    await expect(pane(page, 'program')).toContainText('今天也要AC');
    expect(state.preview).toEqual({ scene: 'board', params: {} });

    // Pin this shot holds it; Undo puts back what it replaced.
    await page.getByTestId('auto-keep').click();
    await expect
      .poll(() => state.autoMoves.find((m) => m.action === 'pause')?.body)
      .toMatchObject({ paused: true });
    await expect(page.getByTestId('auto-cut-state')).toHaveText(
      'Pinned to this shot',
    );
    await banner.getByTestId('auto-undo').click();
    await expect.poll(() => state.program.scene).toBe('board');
    // The console sends switches only: never a cut, a return or a beat.
    expect(
      state.autoMoves.filter((m) => !['on', 'pause'].includes(m.action)),
    ).toEqual([]);
  });

  test('Pin stays at hand while Auto is on, and the switch says why Auto waits', async ({
    page,
  }) => {
    const state = new FakeShow();
    state.auto.driver = { by: 'lee', on_at_ms: NOW - 600_000 };
    await open(page, { state });
    const said = page.getByTestId('auto-cut-state');
    await expect(said).toHaveText('On, turned on by lee');
    await expect(page.getByTestId('auto-banner')).toHaveCount(0);
    await page.getByTestId('auto-keep').click();
    await expect(said).toHaveText('Pinned to this shot');
    await page.getByRole('button', { name: 'Unpin' }).click();
    await expect(said).toHaveText('On, turned on by lee');
    state.manualAt = NOW - 5_000;
    state.version += 1;
    await expect(said).toHaveText('Waiting 15 s after a move by hand');
    state.program = { scene: 'hold', params: {} };
    state.version += 1;
    await expect(said).toHaveText('Waiting: it never leaves Hold card');
    state.held = true;
    state.version += 1;
    await expect(said).toHaveText('Waiting: frame held');
  });

  test('Esc turns it off, but never from a text field', async ({ page }) => {
    const { state } = await open(page);
    await page.getByTestId('auto-cut').click();
    await expect(page.getByTestId('auto-cut-state')).toHaveText(
      'On, turned on by admin',
    );
    // In a field Esc leaves the field, and only that.
    for (const field of ['Filter teams', 'Notice on the bar']) {
      await page.getByLabel(field).focus();
      await page.keyboard.press('Escape');
      await expect(page.getByLabel(field)).not.toBeFocused();
    }
    expect(state.autoMoves.filter((m) => m.action === 'off')).toEqual([]);
    await page.keyboard.press('Escape');
    await expect(page.getByTestId('auto-banner')).toContainText(
      'Auto off: admin turned it off',
    );
    expect(state.autoMoves.filter((m) => m.action === 'off')).toHaveLength(1);
    await expect(page.getByTestId('auto-cut-state')).toHaveText('Off');
  });

  test('the last move names Auto for a cut of its own, else who made it', async ({
    page,
  }) => {
    const state = new FakeShow();
    await open(page, { state });
    await expect(page.getByText('Last move by admin')).toBeVisible();
    state.version += 1;
    state.by = 'auto:admin';
    await page.reload();
    await expect(page.getByText('Last move by Auto')).toBeVisible();
    await expect(page.getByText('auto:admin')).toHaveCount(0);
  });

  test('every console says when Auto waits for suggestions, and when it went off for want of them', async ({
    page,
  }) => {
    const state = new FakeShow();
    state.auto.driver = { by: 'lee', on_at_ms: Date.now() - 600_000 };
    await open(page, { state });
    await expect(page.getByTestId('auto-cut-state')).toHaveText(
      'On, turned on by lee',
    );
    state.suggestions = { heard_ms_ago: 10_000, stale: true, list: [] };
    await expect(page.getByTestId('auto-cut-state')).toHaveText(
      'Waiting for suggestions',
    );
    state.version += 1;
    state.auto = {
      ...state.auto,
      driver: null,
      last: { kind: 'off', reason: 'lapsed', by: 'lee', at_ms: Date.now() },
    };
    await expect(page.getByTestId('auto-banner')).toContainText(
      'Auto off: no suggestions for a minute',
    );
    await expect(page.getByTestId('auto-cut-state')).toHaveText('Off');
    expect(state.autoMoves).toEqual([]);
  });
});

test.describe('director console on a small screen', () => {
  for (const [name, width, height] of [
    ['a tablet', 820, 1180],
    ['a phone', 390, 844],
  ] as const) {
    test(`on ${name} the page scrolls as one column: monitors, the next shot, the standings, then the tabs`, async ({
      page,
    }) => {
      await open(page);
      await page.setViewportSize({ width, height });
      const box = async (testId: string) =>
        (await page.getByTestId(testId).boundingBox())!;
      const tabs = (await page.getByRole('tablist').boundingBox())!;
      const monitor = (await pane(page, 'program').boundingBox())!;
      const take = await box('take');
      const standings = (await page
        .getByTestId('standings')
        .locator('xpath=ancestor::section')
        .boundingBox())!;
      expect(monitor.y + monitor.height).toBeLessThanOrEqual(take.y);
      expect(take.y + take.height).toBeLessThan(standings.y);
      expect(standings.y + standings.height).toBeLessThanOrEqual(tabs.y);
      // Nothing is wider than the screen, and the strip above the monitors
      // ends before they start.
      expect(
        await page.evaluate(
          () => document.documentElement.scrollWidth <= window.innerWidth,
        ),
      ).toBe(true);
      const strip = (await page
        .getByTestId('studio-console')
        .locator('> *')
        .first()
        .boundingBox())!;
      const preview = (await pane(page, 'preview').boundingBox())!;
      expect(strip.y + strip.height).toBeLessThanOrEqual(preview.y);
    });
  }
});

test.describe('feed wall', () => {
  const RELAY_URL = 'http://relay.test:8889';

  // The fake relay answers each offer in the page; one still answering when
  // a check ends is dropped, not reported.
  test.afterEach(({ page }) => page.unrouteAll({ behavior: 'ignoreErrors' }));

  async function openWall(
    page: Page,
    {
      thumbs = true,
      heldBack = false,
      state = new FakeShow(),
      extra = [],
    }: {
      thumbs?: boolean;
      heldBack?: boolean;
      state?: FakeShow;
      extra?: MockRoute[];
    } = {},
  ) {
    let offers: { path: string }[] = [];
    const opened = await open(page, {
      state,
      routes: [
        ...extra,
        studio('GET /feeds', () =>
          feeds({
            relay_url: RELAY_URL,
            tokens_enforced: true,
          }),
        ),
        studio('GET /relay/feeds', () => relayStatus()),
        studio('GET /capture', () => ({ ...capture(), thumbs })),
        ['GET', at(`${FEED}/board`), () => board(heldBack)],
      ],
      before: async (page) => {
        offers = await serveRelay(page, RELAY_URL, KEY, 0);
      },
    });
    await page
      .getByTestId('lower-switch')
      .getByRole('radio', { name: 'Feed wall' })
      .click();
    return { ...opened, offers: () => offers };
  }

  const wall = (page: Page) => page.getByTestId('feed-wall');
  const tile = (page: Page, team: number) =>
    wall(page).locator(`li[data-team="${team}"]`);

  test('every team has a tile, and only the tiles on screen play their small copies', async ({
    page,
  }) => {
    const { offers } = await openWall(page);
    await expect(wall(page).locator('li[data-team]')).toHaveCount(200);
    const playing = wall(page).locator('li[data-state="live"]');
    await expect(playing.first()).toBeVisible();
    const live = await playing.count();
    expect(live).toBeGreaterThan(0);
    expect(live).toBeLessThan(48);
    // Every tile playing asks for its screen and webcam copies, never a full
    // feed. Which tiles play is read again each time: on a loaded machine
    // the console's own stutter guard may lower the cap meanwhile.
    await expect
      .poll(async () => {
        const teams = await playing.evaluateAll((tiles) =>
          tiles.map((tile) => (tile as HTMLElement).dataset.team),
        );
        const asked = new Set(offers().map((offer) => offer.path));
        return (
          teams.length > 0 &&
          teams.every(
            (team) =>
              asked.has(`/c1/u${team}/screen-thumb/whep`) &&
              asked.has(`/c1/u${team}/cam-thumb/whep`),
          )
        );
      })
      .toBe(true);
    const paths = offers().map((offer) => offer.path);
    expect(
      paths.every((path) => /\/c1\/u\d+\/(screen|cam)-thumb\/whep$/.test(path)),
    ).toBe(true);
    // An up team's tile plays both its copies.
    await expect(
      tile(page, 1010).locator('video[data-state="playing"]'),
    ).toHaveCount(2);
    // The teams far down the wall rest until they are scrolled to; then the
    // first of them on screen plays.
    await expect(tile(page, 1199)).toHaveAttribute('data-state', 'resting');
    await tile(page, 1199).scrollIntoViewIfNeeded();
    const firstLive = async () =>
      Number(
        await wall(page)
          .locator('li[data-state="live"]')
          .first()
          .getAttribute('data-team'),
      );
    await expect.poll(firstLive).toBeGreaterThan(1100);
    const first = await firstLive();
    expect(paths.some((path) => path.includes(`/u${first}/`))).toBe(false);
    await expect
      .poll(() => offers().some((offer) => offer.path.includes(`/u${first}/`)))
      .toBe(true);
    await expect(page.getByTestId('wall-live')).toContainText('of 200');
  });

  test('a fast scroll past tiles opens none of their feeds; the tiles it stops on play', async ({
    page,
  }) => {
    const { offers } = await openWall(page);
    await expect(
      wall(page).locator('li[data-state="live"]').first(),
    ).toBeVisible();
    // The page's timers hold while the list scrolls, so the wall's settle
    // wait cannot lapse between the two scrolls however slow the machine.
    await page.clock.pauseAt(NOW + 1_000);
    // Each scroll is waited out by the intersection answer the wall reads
    // too, and every tile that turns live meanwhile is noted.
    const list = wall(page).locator('ul');
    const scroll = (to: 'middle' | 'end') =>
      list.evaluate(async (list, to) => {
        type Watch = {
          next: () => Promise<void>;
          wentLive: Set<string>;
          stop: () => void;
        };
        const host = window as unknown as { wallWatch?: Watch };
        if (!host.wallWatch) {
          let answered = () => {};
          const watcher = new IntersectionObserver(() => answered(), {
            root: list,
          });
          const wentLive = new Set<string>();
          const states = new MutationObserver((changes) => {
            for (const change of changes) {
              const tile = change.target as HTMLElement;
              if (tile.dataset.state === 'live' && tile.dataset.team)
                wentLive.add(tile.dataset.team);
            }
          });
          states.observe(list, {
            subtree: true,
            attributeFilter: ['data-state'],
          });
          const first = new Promise<void>((done) => {
            answered = done;
          });
          for (const tile of Array.from(list.querySelectorAll('[data-team]')))
            watcher.observe(tile);
          await first;
          host.wallWatch = {
            next: () =>
              new Promise<void>((done) => {
                answered = done;
              }),
            wentLive,
            stop: () => {
              watcher.disconnect();
              states.disconnect();
            },
          };
        }
        const watch = host.wallWatch;
        const answer = watch.next();
        list.scrollTop =
          to === 'middle' ? list.scrollHeight / 2 : list.scrollHeight;
        await answer;
        const box = list.getBoundingClientRect();
        const onScreen = Array.from(
          list.querySelectorAll<HTMLElement>('[data-team]'),
        )
          .filter((tile) => {
            const at = tile.getBoundingClientRect();
            return at.bottom > box.top && at.top < box.bottom;
          })
          .map((tile) => tile.dataset.team!);
        if (to === 'end') watch.stop();
        return { onScreen, wentLive: [...watch.wentLive] };
      }, to);
    const { onScreen: passed } = await scroll('middle');
    // Animation frames run while the timers hold, so the wall renders what
    // the middle scroll left it.
    await page.clock.runFor(100);
    const { wentLive } = await scroll('end');
    expect(wentLive.filter((team) => passed.includes(team))).toEqual([]);
    await page.clock.runFor(1_000);
    await page.clock.resume();
    expect(passed.length).toBeGreaterThan(0);
    await expect(tile(page, 1199)).toHaveAttribute('data-state', 'live');
    await expect
      .poll(() => offers().some((offer) => offer.path.includes('/u1199/')))
      .toBe(true);
    const paths = offers().map((offer) => offer.path);
    for (const team of passed)
      expect(paths.some((path) => path.includes(`/u${team}/`))).toBe(false);
  });

  test('the wall’s controls fit one row on a 1280 screen', async ({
    page,
  }, info) => {
    test.skip(info.project.name !== 'desktop');
    await page.setViewportSize({ width: 1280, height: 800 });
    await openWall(page);
    const toolbar = page.getByTestId('wall-toolbar');
    const filter = page.getByTestId('wall-filter');
    const [bar, control] = await Promise.all([
      toolbar.boundingBox(),
      filter.boundingBox(),
    ]);
    // One row: the bar is no taller than one control and its padding.
    expect(bar!.height).toBeLessThan(control!.height * 1.8);
  });

  test('a tile puts its team in preview, then takes it on air', async ({
    page,
  }) => {
    const state = new FakeShow();
    await openWall(page, { state });
    const team = board(false).rows[10]!;
    await tile(page, team.user_id)
      .getByRole('button', { name: `${team.display_name} to preview` })
      .click();
    await expect
      .poll(() => state.preview)
      .toEqual({ scene: 'team', params: { team: team.user_id } });
    await tile(page, team.user_id).getByTestId('wall-take').click();
    await expect.poll(() => state.program.scene).toBe('team');
    await expect(
      tile(page, team.user_id).getByText('On air', { exact: true }),
    ).toBeVisible();
  });

  test('side by side, one search narrows the standings and the wall, and a team picked in one comes into view in the other', async ({
    page,
  }) => {
    const { state } = await openWall(page);
    const lower = page.getByTestId('lower-switch');
    await lower.getByRole('radio', { name: 'Side by side' }).click();
    const standings = page.getByTestId('standings');
    await expect(standings).toBeVisible();
    await expect(wall(page)).toBeVisible();
    // One search box, the standings', for both.
    await expect(page.getByLabel('Find a team')).toBeHidden();
    await page.getByLabel('Filter teams').fill('Team 150');
    await expect(standings.locator('tbody tr')).toHaveCount(1);
    await expect(wall(page).locator('li[data-team]')).toHaveCount(1);
    await page.getByLabel('Filter teams').fill('');
    // A row far down the standings: its tile scrolls into view on the wall.
    const team = board(false).rows[149]!;
    await standings.locator(`tr[data-team="${team.user_id}"]`).click();
    await expect.poll(() => state.preview.params.team).toBe(team.user_id);
    await expect(tile(page, team.user_id)).toBeInViewport();
    // And a tile picked on the wall brings its row into view.
    await wall(page)
      .locator('ul')
      .evaluate((list) => (list.scrollTop = 0));
    await tile(page, 1003).getByRole('button').first().click();
    await expect(standings.locator('tr[data-team="1003"]')).toBeInViewport();
  });

  test('side by side, a refresh of the board leaves a wall the director scrolled where it is', async ({
    page,
  }) => {
    // Every read of the board differs, as a contest's does: two teams at
    // its foot trade places each time, so the wall's tiles are reordered.
    let reads = 0;
    const { state } = await openWall(page, {
      extra: [
        [
          'GET',
          at(`${FEED}/board`),
          () => {
            const feed = board(false);
            reads += 1;
            feed.rows[199]!.penalty_minutes = 9_000 + reads;
            if (reads % 2 === 1) {
              const [a, b] = [feed.rows[198]!, feed.rows[199]!];
              feed.rows[198] = { ...b, rank: a.rank };
              feed.rows[199] = { ...a, rank: b.rank };
            }
            return feed;
          },
        ],
      ],
    });
    await page
      .getByTestId('lower-switch')
      .getByRole('radio', { name: 'Side by side' })
      .click();
    const team = board(false).rows[149]!;
    await page
      .getByTestId('standings')
      .locator(`tr[data-team="${team.user_id}"]`)
      .click();
    await expect.poll(() => state.preview.params.team).toBe(team.user_id);
    await expect(tile(page, team.user_id)).toBeInViewport();
    const list = wall(page).locator('ul');
    await list.evaluate((el) => (el.scrollTop = 0));
    // Two more boards are read and drawn; the wall stays at the top.
    const before = reads;
    await runClockUntil(
      page,
      async () => expect(reads).toBeGreaterThan(before + 1),
      { stepMs: 2_000 },
    );
    // The board drawn is one read after the scroll: its marked team's time
    // is the count of the read it came from.
    const time = page
      .getByTestId('standings')
      .locator(`tr[data-team="${board(false).rows[199]!.user_id}"] td`)
      .nth(3);
    await expect
      .poll(async () => Number(await time.textContent()))
      .toBeGreaterThan(9_000 + before + 1);
    expect(await list.evaluate((el) => el.scrollTop)).toBe(0);
    await expect(tile(page, 1001)).toBeInViewport();
  });

  test('the wall keeps its filter and the search while the standings are shown instead', async ({
    page,
  }) => {
    await openWall(page);
    const lower = page.getByTestId('lower-switch');
    await page
      .getByTestId('wall-filter')
      .getByRole('radio', { name: 'Top 13' })
      .click();
    await page.getByLabel('Find a team').fill('Zhejiang');
    const shown = await wall(page).locator('li[data-team]').count();
    expect(shown).toBeLessThan(12);
    await lower.getByRole('radio', { name: 'Standings' }).click();
    await expect(page.getByLabel('Filter teams')).toHaveValue('Zhejiang');
    await lower.getByRole('radio', { name: 'Feed wall' }).click();
    await expect(
      page.getByTestId('wall-filter').getByRole('radio', { name: 'Top 13' }),
    ).toBeChecked();
    await expect(wall(page).locator('li[data-team]')).toHaveCount(shown);
  });

  test('filters narrow the wall with no typing, and a seat finds its team', async ({
    page,
  }) => {
    await openWall(page);
    const filter = page.getByTestId('wall-filter');
    await filter.getByRole('radio', { name: 'Top 13' }).click();
    await expect(wall(page).locator('li[data-team]')).toHaveCount(13);
    await filter.getByRole('radio', { name: 'Around' }).click();
    await expect(
      page.getByText('Put a team in preview to see the teams around it.'),
    ).toBeVisible();
    await filter.getByRole('radio', { name: 'All' }).click();
    await page.getByRole('textbox', { name: 'Find a team' }).fill('Hall B 07');
    await expect(wall(page).locator('li[data-team]')).toHaveCount(1);
    await expect(wall(page).locator('li[data-team]')).toHaveAttribute(
      'data-team',
      '1056',
    );
  });

  test('keys typed in the school picker stay in it, and direct again after the pick', async ({
    page,
  }) => {
    const { state } = await openWall(page);
    await page.getByTestId('auto-cut').click();
    await expect.poll(() => state.auto.driver).not.toBeNull();
    const picker = page.getByTestId('wall-school');
    await picker.click();
    await expect(page.getByRole('listbox')).toBeVisible();
    for (const key of ['h', 'u', '1', 'Escape']) {
      await page.keyboard.press(key);
    }
    await expect(page.getByRole('listbox')).toHaveCount(0);
    await picker.click();
    await page.keyboard.press('ArrowDown');
    await page.keyboard.press('Space');
    await expect(page.getByRole('listbox')).toHaveCount(0);
    expect(state.moves).toEqual([]);
    expect(state.auto.driver).not.toBeNull();
    // The pick leaves the picker: the next key directs, once.
    await expect(picker).not.toBeFocused();
    await page.keyboard.press('h');
    await expect.poll(() => state.held).toBe(true);
    expect(state.moves.map((move) => move.action)).toEqual(['hold']);
  });

  test('a suggested team’s tile says why it is worth a cut', async ({
    page,
  }) => {
    const state = new FakeShow();
    state.suggestions.list = [FIRST_SOLVE_OF_C];
    await openWall(page, {
      state,
      extra: [['GET', at(`${FEED}/runs`), firstSolveOfC]],
    });
    await expect(tile(page, 1003).getByTestId('wall-reason')).toHaveText(
      '今天也要AC solves C first',
    );
  });

  test('a tile with no picture says why', async ({ page }) => {
    await openWall(page);
    // Team 2's webcam and screen dropped; team 5's machine never sent.
    await expect(tile(page, 1001)).toHaveAttribute('data-state', 'down');
    await expect(tile(page, 1001)).toContainText(
      'Feed dropped: the machine stopped sending',
    );
    await expect(tile(page, 1005)).toHaveAttribute('data-state', 'never');
    await expect(tile(page, 1005)).toContainText(
      'No machine has sent this team’s feed',
    ); // Team 9's screen copy dropped while its full feed runs.
    await expect(tile(page, 1008)).toHaveAttribute('data-state', 'copyLost');
    await expect(tile(page, 1008)).toContainText(
      'Small copy dropped. It restarts once the team is off air.',
    );
  });

  test('with on-demand feeds, a cold team still plays its small copies, each tile says whether a cut plays the full feed at once, and the team rested on or picked warms', async ({
    page,
  }) => {
    const looks: { hovered: number | null; selected: number | null }[] = [];
    page.on('request', (request) => {
      if (
        request.method() === 'POST' &&
        request.url().includes('/feeds/looking')
      )
        looks.push(request.postDataJSON());
    });
    const relay = relayStatus();
    const cold = { state: 'cold', readers: 0, kbps: null };
    // Team 1011's machine holds both full feeds back; its copies are up.
    const team11 = relay.teams.find((team) => team.user_id === 1011)!;
    Object.assign(team11, { cam: cold, screen: cold });
    await openWall(page, {
      extra: [
        studio('GET /relay/feeds', () => relay),
        studio('GET /capture', () => ({ ...capture(), on_demand: true })),
        studio('POST /feeds/looking', () => ({
          on: true,
          repeat_secs: 10,
          warm: [],
        })),
      ],
    });
    await expect(tile(page, 1011)).toHaveAttribute('data-state', 'live');
    await expect(tile(page, 1011)).toHaveAttribute('data-warmth', 'cold');
    await expect(tile(page, 1010)).toHaveAttribute('data-warmth', 'warm');
    await expect(
      tile(page, 1010).getByRole('img', { name: /^Warm/ }),
    ).toBeVisible();
    // A pointer passing over a tile warms nothing; one resting on it does.
    // The page's timers hold between the hovers, so the pass stays a pass
    // however slow the machine. The rest is told only after the pass would
    // have been, had it counted.
    await page.clock.pauseAt(NOW + 60_000);
    await tile(page, 1012).hover();
    await page.clock.runFor(HOVER_DWELL_MS - 1);
    await tile(page, 1013).hover();
    await page.clock.runFor(HOVER_DWELL_MS);
    await expect
      .poll(() => looks.some((look) => look.hovered === 1013))
      .toBe(true);
    await page.clock.resume();
    expect(looks.some((look) => look.hovered === 1012)).toBe(false);
    // A team picked to preview stays warm after the pointer leaves.
    await tile(page, 1013)
      .getByRole('button', { name: /to preview$/ })
      .click();
    await page.mouse.move(0, 0);
    await expect
      .poll(() => looks.at(-1))
      .toEqual({ hovered: null, selected: 1013 });
  });

  test('with the small copies off, no tile asks the relay', async ({
    page,
  }) => {
    const { offers } = await openWall(page, { thumbs: false });
    await expect(tile(page, 1010)).toHaveAttribute('data-state', 'copiesOff');
    await expect(tile(page, 1010)).toContainText(
      'Small copies are off in setup',
    );
    expect(offers()).toEqual([]);
  });

  test('while results are hidden, the wall says screens may not go on air', async ({
    page,
  }) => {
    await openWall(page, { heldBack: true });
    await expect(page.getByTestId('wall-held')).toHaveText(
      'Results are hidden: screens are visible to you here, not allowed on air',
    );
    await page
      .getByTestId('wall-view')
      .getByRole('radio', { name: 'Webcams' })
      .click();
    await expect(page.getByTestId('wall-held')).toHaveCount(0);
  });

  test('while staff let screens on air during the freeze, the console and the wall say so', async ({
    page,
  }) => {
    await open(page, {
      routes: [
        studio('GET /feeds', () =>
          feeds({
            relay_url: RELAY_URL,
            tokens_enforced: true,
            screens_while_held: true,
          }),
        ),
        studio('GET /relay/feeds', () => relayStatus()),
        studio('GET /capture', () => capture()),
        ['GET', at(`${FEED}/board`), () => board(true)],
      ],
    });
    await expect(page.getByTestId('screens-while-held-on')).toHaveText(
      'Screens allowed on air while results are hidden',
    );
    // The mocked server has live updates off: the console says how often
    // it reads, as a setting, not as a fault.
    const line = page.getByTestId('live-line');
    await expect(line).toHaveText('Live updates off, reading every 1 s');
    await expect(line).toHaveAttribute('data-live-reason', 'off');
    await expect(line).toHaveAttribute(
      'title',
      'An admin turned live updates off. The page reads on its own.',
    );
    await page
      .getByTestId('lower-switch')
      .getByRole('radio', { name: 'Feed wall' })
      .click();
    await expect(page.getByTestId('wall-held')).toHaveText(
      'Screens allowed on air while results are hidden',
    );
  });

  test('a live stream the server cannot keep reads as a fault, in amber', async ({
    page,
  }) => {
    await open(page, {
      before: (p) =>
        p.route(/\/api\/v1\/contests\/1\/events$/, (route) =>
          route.fulfill({
            status: 500,
            json: { code: 'INTERNAL', message: 'down' },
          }),
        ),
    });
    const line = page.getByTestId('live-line');
    await expect(line).toHaveAttribute('data-live-reason', 'down');
    await expect(line).toHaveText('No live connection, reading every 1 s');
    await expect(line).toHaveClass(/text-amber-700/);
  });

  test('reads the server stops answering are told in red, and clear once it answers', async ({
    page,
  }) => {
    await open(page, {
      before: (p) =>
        p.route(/\/api\/v1\/contests\/1\/events$/, (route) =>
          route.fulfill({
            status: 500,
            json: { code: 'INTERNAL', message: 'down' },
          }),
        ),
    });
    await expect(page.getByTestId('console-stale')).toHaveCount(0);
    let failing = true;
    await page.route(
      /\/api\/v1\/p\/studio\/api\/plugins\/studio\/contests\/1\/show$/,
      (route, request) =>
        failing && request.method() === 'GET'
          ? route.fulfill({
              status: 503,
              json: { code: 'DATABASE_UNAVAILABLE', message: 'down' },
            })
          : route.fallback(),
    );
    const stale = page.getByTestId('console-stale');
    await expect(stale).toContainText('This console', { timeout: 15_000 });
    await expect(stale).toContainText(
      /Not updating for \d+ s: check this computer’s network/,
    );
    await expect(stale).toHaveAttribute('data-tone', 'alarm');
    failing = false;
    await expect(stale).toHaveCount(0);
  });

  test('without a relay, the console shows only the standings', async ({
    page,
  }) => {
    await open(page);
    await expect(page.getByTestId('lower-switch')).toHaveCount(0);
    await expect(page.getByTestId('standings')).toBeVisible();
  });
});
