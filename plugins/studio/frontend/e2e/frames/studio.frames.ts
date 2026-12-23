import { readFileSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';

import {
  ErrorReply,
  expect,
  mockApi,
  NOW,
  type Page,
  test,
} from '../../../../../packages/web/e2e/api';
import {
  freeze,
  type Limits,
  type Marks,
  Reel as Shot,
} from '../../../../../packages/web/e2e/frames/capture';
import type { Show } from '../../src/contract.gen';
import { instantiate, TEMPLATES } from '../../src/slate/templates';
import {
  board,
  ceremony,
  climbed,
  FEED,
  feeds,
  floor,
  runs,
  servePictures,
  SHOW,
  show,
} from '../data';
import { serveRelay } from '../relay';
import { keyOf, studio } from '../studio';

// The program screen's reels for the frame checker (`scripts/frame-check`):
// every scene and every cut between them, each data change landing both
// while something animates and once all is still, in both languages, every
// frame of it at 60 fps.

/** What the checker follows on the program screen. */
const MARKS: Marks = {
  screen: '.bc-screen',
  sheet: ['.scene.in .board .sheet', '.board .sheet'],
  row: '.row',
  flying: '.flying',
  lifted: '.lifted',
  name: '.team',
  cell: '.cell, .gap',
  flourishes: [
    {
      group: '.ticker, .tc .runs',
      kind: 'list',
      parts: '.item',
      animations: ['bc-open', 'bc-close', 'bc-award', 'bc-award-place'],
    },
    {
      group: '.layer:has(> .scrim)',
      kind: 'award',
      parts: ':scope, .fs.award, .fs.award .letter',
      animations: ['bc-open', 'bc-close', 'bc-award', 'bc-award-place'],
      ownAnimations: ['bc-fade-in', 'bc-fade-out'],
    },
    {
      // A cut to or from a slate: the scenes dissolve, one over the other,
      // and so do slates within theirs.
      group: '.scene:has(> .bc-slate)',
      kind: 'award',
      parts: ':scope',
      ownAnimations: ['bc-fade-in', 'bc-fade-out'],
    },
    {
      group: '.reveal',
      kind: 'reveal',
      parts: ':scope',
      transitions: ['grid-template-rows'],
    },
  ],
};

/** The board's 64 px rows, the most the sheet carries in a frame, and the
    step and swap the screen's styles play. */
const LIMITS: Limits = {
  rowPx: 64,
  maxFramePx: 32,
  stepMs: 300,
  stepEase: [0.3, 0, 0.7, 1],
  swapRiseEm: 0.5,
  swapMs: 300,
  swapEase: [0.4, 0, 0.2, 1],
};

/** A reel of the program screen. */
class Reel extends Shot {
  constructor(page: Page, name: string) {
    super(page, name, MARKS, LIMITS);
  }
}

const KEY = keyOf('overlay', 'obs');
const RELAY = 'http://relay.test:8889';
const at = (path: string) => new RegExp(`^${path.replace(/[/.]/g, '\\$&')}$`);
const SLATES = SHOW.replace(/\/show$/, '/slates');
const DESK = 'venue-desk';
const DELIVERIES = `/p/${DESK}/api/plugins/${DESK}/contests/1/deliveries`;

const words = (locale: string) => {
  const pack = readFileSync(
    new URL(`../../../i18n/${locale}.toml`, import.meta.url),
    'utf8',
  );
  const table = new Map(
    [...pack.matchAll(/^'([^']+)' = '(.*)'$/gm)].map((m) => [m[1], m[2]]),
  );
  return (key: string) => table.get(key) ?? key;
};

const anonymous = (locale: string) => (i: number) =>
  locale === 'en'
    ? `Team ${String(i + 1).padStart(3, '0')} University`
    : `第 ${String(i + 1).padStart(3, '0')} 队`;

type Rows = ReturnType<typeof board>['rows'];

/** Everything the overlay reads, changed by the scenario as it runs. */
class World {
  shot: Show = show('board');
  live: ReturnType<typeof board>;
  feed: object | null = null;
  runList = runs(false);
  working: number[] = [];
  /** The slates the studio serves, by id. */
  slates: Record<string, object> = {};
  deliveries: object = { version: 'v1', colors: {}, deliveries: [] };
  served: Record<string, number> = {};
  readonly locale: string;
  constructor(locale: string) {
    this.locale = locale;
    const name = anonymous(locale);
    const b = board(false, { teams: 240 });
    this.live = {
      ...b,
      rows: b.rows.map((r, i) => ({
        ...r,
        display_name: name(i),
        organization: `School ${i % 30}`,
      })),
    };
    this.runList = {
      ...this.runList,
      runs: this.runList.runs.map((r) => ({
        ...r,
        display_name: name(r.user_id - 1000),
      })),
    };
  }
  count(what: string) {
    this.served[what] = (this.served[what] ?? 0) + 1;
  }
}

async function open(
  page: Page,
  w: World,
  /** Serves the relay in place of the painted one. */
  relay?: (page: Page) => Promise<void>,
) {
  await page.setViewportSize({ width: 1920, height: 1080 });
  await page.addInitScript((lang) => {
    if (lang !== 'en') localStorage.setItem('broccoli-locale', lang);
  }, w.locale);
  if (relay) await relay(page);
  else await serveRelay(page, RELAY, KEY);
  await servePictures(page, KEY, new Set());
  await mockApi(page, 'guest', {
    plugins: ['studio'],
    pluginRoutes: [
      studio('GET /show', () => (w.count('show'), w.shot)),
      ['GET', at(`${FEED}/board`), () => (w.count('board'), w.live)],
      ['GET', at(`${FEED}/runs`), () => (w.count('runs'), w.runList)],
      ['GET', at(`${FEED}/ceremony`), () => (w.count('ceremony'), w.feed)],
      studio('GET /feeds', () =>
        feeds({
          relay_url: RELAY,
          tokens_enforced: true,
          small_copies: relay !== undefined,
        }),
      ),
      studio(
        'GET /activity',
        () => (w.count('activity'), { working: w.working }),
      ),
      studio('GET /floor', () => floor(240)),
      [
        'GET',
        new RegExp(`${at(SLATES).source.slice(0, -1)}\\/\\d+$`),
        (url: URL) => (
          w.count('slate'),
          w.slates[url.pathname.split('/').pop()!]
        ),
      ],
      [
        'GET',
        /^\/contests\/1\/feeds$/,
        () => [
          {
            plugin_id: DESK,
            kind: 'deliveries',
            path: `/api/plugins/${DESK}/contests/1/deliveries`,
            label: `${DESK}.feed.deliveries`,
          },
        ],
      ],
      ['GET', at(DELIVERIES), () => (w.count('deliveries'), w.deliveries)],
    ],
  });
  await freeze(page);
  await page.goto(`/screen/contests/1/program#key=${KEY}`);
}

/** Changes the world and waits, the animations held where they stand,
    until `route` has been read again and the page has drawn the answer. */
async function land(page: Page, w: World, route: string, change: () => void) {
  const before = w.served[route] ?? 0;
  change();
  // Read twice: the answer to the read under way may predate the change.
  await expect
    .poll(() => w.served[route] ?? 0, { timeout: 20_000 })
    .toBeGreaterThan(before + 1);
  await page.evaluate(
    () =>
      new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(r))),
  );
}

/** Steps until nothing runs. */
const settle = (reel: Reel) => reel.until(async () => true, 900);

/** A team `from` places down climbing to `to`, taking the cells of the team it passes. */
const solve = (w: World, from: number, to: number) => {
  w.live = { ...w.live, rows: climbed(w.live.rows as Rows, from, to) as Rows };
};

/** A new run at the head of the ticker. */
const run = (w: World, id: number, team: number, verdict: string) => {
  const name = anonymous(w.locale);
  w.runList = {
    ...w.runList,
    runs: [
      {
        id,
        user_id: 1000 + team,
        username: `team${team}`,
        display_name: name(team),
        problem_id: 102,
        label: 'C',
        contest_seconds: 3700,
        submitted_at_ms: NOW,
        status: 'judged',
        judged_at_ms: NOW,
        accepted: verdict === 'Accepted',
        verdict,
        first_solve: false,
      } as (typeof w.runList.runs)[number],
      ...w.runList.runs.slice(0, 11),
    ],
  };
};

const LOCALES = ['en', 'zh-CN'];

for (const locale of LOCALES) {
  const tag = locale === 'en' ? 'en' : 'zh';

  test(`sweep board ${tag}`, async ({ page }) => {
    test.setTimeout(1_800_000);
    const w = new World(locale);
    await open(page, w);
    const reel = new Reel(page, `sweep-board-${tag}`);
    reel.mark('load');
    await settle(reel);
    reel.mark('solve, still');
    await land(page, w, 'board', () => solve(w, 9, 4));
    await settle(reel);
    reel.mark('run in ticker, still');
    await land(page, w, 'runs', () => run(w, 6001, 9, 'Accepted'));
    await settle(reel);
    reel.mark('solve, then another mid-climb');
    await land(page, w, 'board', () => solve(w, 12, 7));
    await reel.run(8);
    await land(page, w, 'board', () => solve(w, 11, 2));
    await land(page, w, 'runs', () => run(w, 6002, 11, 'WrongAnswer'));
    await settle(reel);
    reel.mark('notice in');
    await land(
      page,
      w,
      'show',
      () =>
        (w.shot = show('board', {
          notice:
            locale === 'en'
              ? 'Problem D statement corrected'
              : 'D 题题面已更正',
        })),
    );
    await reel.run(6);
    reel.mark('notice changes mid-animation');
    await land(
      page,
      w,
      'show',
      () =>
        (w.shot = show('board', {
          notice:
            locale === 'en' ? 'Clarification on problem F' : 'F 题有新的澄清',
        })),
    );
    await settle(reel);
    reel.mark('notice out');
    await land(page, w, 'show', () => (w.shot = show('board')));
    await settle(reel);
    reel.mark('chat in');
    const chat = {
      msg_id: 'm1',
      name: locale === 'en' ? 'viewer42' : '今天也要AC',
      text:
        locale === 'en' ? 'that C solution was clever' : 'C 题这个做法太妙了',
    };
    await land(
      page,
      w,
      'show',
      () => (w.shot = { ...show('board', { chat }), on_air_at_ms: NOW }),
    );
    await reel.run(6);
    reel.mark('solve mid chat');
    await land(page, w, 'board', () => solve(w, 20, 15));
    await settle(reel);
    reel.mark('chat out');
    await land(
      page,
      w,
      'show',
      () =>
        (w.shot = { ...show('board', { chat }), on_air_at_ms: NOW - 13_000 }),
    );
    await settle(reel);
    reel.mark('page turn');
    await land(page, w, 'show', () => (w.shot = show('board', { page: 1 })));
    await reel.run(6);
    reel.mark('solve mid page turn');
    await land(page, w, 'board', () => solve(w, 30, 22));
    await settle(reel);
    reel.mark('page back');
    await land(page, w, 'show', () => (w.shot = show('board', { page: 0 })));
    await settle(reel);
  });

  test(`sweep cuts ${tag}`, async ({ page }) => {
    test.setTimeout(1_800_000);
    const w = new World(locale);
    await open(page, w);
    const reel = new Reel(page, `sweep-cuts-${tag}`);
    reel.mark('load board');
    await settle(reel);
    const steps: [string, Show, (() => void) | null, string][] = [
      ['team', show('team', { team: 1003 }), () => solve(w, 3, 1), 'board'],
      [
        'split',
        show('split', { teams: [1000, 1001, 1002, 1003] }),
        () => solve(w, 2, 0),
        'board',
      ],
      [
        'split of 8',
        show('split', {
          teams: [1000, 1001, 1002, 1003, 1004, 1005, 1006, 1007],
        }),
        () => solve(w, 6, 1),
        'board',
      ],
      ['stats', show('stats'), () => solve(w, 40, 30), 'board'],
      ['first-solve', show('first-solve', { problem: 'F' }), null, ''],
      [
        'lower-third',
        show('lower-third', {
          name: 'Li Hua',
          role: locale === 'en' ? 'Head judge' : '裁判长',
        }),
        null,
        '',
      ],
      [
        'paused',
        show('paused', {
          reason: locale === 'en' ? 'Network issue' : '网络故障',
          note: locale === 'en' ? 'Back in five minutes' : '五分钟后恢复',
        }),
        null,
        '',
      ],
      [
        'hold',
        show('hold', { text: locale === 'en' ? 'Back shortly' : '稍后回来' }),
        null,
        '',
      ],
      ['board', show('board'), () => solve(w, 50, 44), 'board'],
    ];
    for (const [scene, shot, change, route] of steps) {
      reel.mark(`cut to ${scene}`);
      await land(page, w, 'show', () => (w.shot = shot));
      await reel.run(10);
      if (change) {
        reel.mark(`data lands mid-cut to ${scene}`);
        await land(page, w, route, change);
      }
      await settle(reel);
      reel.mark(`still on ${scene}, data lands`);
      if (scene === 'lower-third')
        await land(
          page,
          w,
          'show',
          () =>
            (w.shot = show('lower-third', {
              name: 'Wang Fang',
              role: locale === 'en' ? 'Commentator' : '解说',
            })),
        );
      else if (scene === 'hold')
        await land(
          page,
          w,
          'show',
          () =>
            (w.shot = show('hold', {
              text: locale === 'en' ? 'Awards at four' : '四点颁奖',
            })),
        );
      else if (scene === 'team') {
        await land(page, w, 'runs', () => run(w, 6100, 3, 'Accepted'));
        w.working = [1003];
      } else await land(page, w, 'board', () => solve(w, 60, 55));
      await settle(reel);
    }
  });

  test(`sweep ceremony ${tag}`, async ({ page }) => {
    test.setTimeout(1_800_000);
    const w = new World(locale);
    const name = anonymous(locale);
    const base = ceremony({ placed: 200 });
    const rows = base.rows.map((r, i) => ({ ...r, display_name: name(i) }));
    const team = rows[30]!;
    w.shot = show('ceremony');
    w.feed = {
      ...base,
      rows,
      focus: { user_id: team.user_id, moment: 'armed', problem: 0 },
    };
    await open(page, w);
    const reel = new Reel(page, `sweep-ceremony-${tag}`);
    reel.mark('load armed');
    await settle(reel);
    reel.mark('revealed: climb 30 to 24');
    const after = climbed(rows, 30, 24);
    await land(
      page,
      w,
      'ceremony',
      () =>
        (w.feed = {
          ...base,
          rows: after,
          focus: { user_id: team.user_id, moment: 'revealed', problem: 0 },
        }),
    );
    await reel.run(20);
    reel.mark('placed lands mid-climb');
    await land(
      page,
      w,
      'ceremony',
      () =>
        (w.feed = {
          ...base,
          rows: after,
          focus: { user_id: team.user_id, moment: 'placed' },
        }),
    );
    await settle(reel);
    reel.mark('award');
    const winner = {
      ...after[0]!,
      award: {
        id: 'first',
        tier: 1,
        label_key: 'studio.console.scenes.ceremony',
      },
    };
    await land(
      page,
      w,
      'ceremony',
      () =>
        (w.feed = {
          ...base,
          rows: [winner, ...after.slice(1)],
          focus: { user_id: winner.user_id, moment: 'awarded' },
        }),
    );
    await settle(reel);
    reel.mark('next armed, award leaves');
    const next = after[5]!;
    await land(
      page,
      w,
      'ceremony',
      () =>
        (w.feed = {
          ...base,
          rows: after,
          focus: { user_id: next.user_id, moment: 'armed', problem: 2 },
        }),
    );
    await settle(reel);
    reel.mark('cut to board');
    await land(page, w, 'show', () => (w.shot = show('board')));
    await settle(reel);
  });

  test(`sweep slate and floor ${tag}`, async ({ page }) => {
    test.setTimeout(1_800_000);
    const w = new World(locale);
    const t = words(locale);
    const plain = instantiate(TEMPLATES[0]!, t);
    const map = instantiate(TEMPLATES.find((x) => x.id === 'floor')!, t)!;
    // The map reads its deliveries from the desk's feed.
    Object.assign(map.blocks.find((b) => b.kind === 'floor')!.props, {
      room: 'Hall A',
      deliveries: DESK,
      desk_row: 1,
      desk_col: 1,
    });
    w.slates[7] = { id: 7, name: 'slate', version: 2, slate: plain };
    const solvedOf = (row: Rows[number]) =>
      row.cells.flatMap((c, j) => (c.status === 'solved' ? [j] : []));
    const colours = Object.fromEntries(
      w.live.problems.map((p, k) => [String(p.id), `hsl(${k * 27} 70% 50%)`]),
    );
    const deliveries = (n: number, version: string, flip = false) => ({
      version,
      colors: colours,
      deliveries: (w.live.rows as Rows).slice(0, n).flatMap((row, i) =>
        solvedOf(row)
          .slice(0, 2)
          .map((j, k) => ({
            user_id: row.user_id,
            problem_id: w.live.problems[j]!.id,
            state: ((i + k) % 3 === 0) !== flip ? 'out' : 'handed',
          })),
      ),
    });
    w.deliveries = deliveries(30, 'v1');
    await open(page, w);
    const reel = new Reel(page, `sweep-slate-${tag}`);
    reel.mark('load board');
    await settle(reel);
    reel.mark('cut to slate');
    await land(
      page,
      w,
      'show',
      () => (w.shot = show('slate', { slate: 7, version: 2 })),
    );
    await settle(reel);
    reel.mark('cut to floor map');
    w.slates[8] = { id: 8, name: 'floor', version: 1, slate: map };
    await land(
      page,
      w,
      'show',
      () => (w.shot = show('slate', { slate: 8, version: 1 })),
    );
    await settle(reel);
    reel.mark('deliveries land, still');
    await land(
      page,
      w,
      'deliveries',
      () => (w.deliveries = deliveries(60, 'v2')),
    );
    await settle(reel);
    reel.mark('solve lands on the map');
    await land(page, w, 'board', () => solve(w, 8, 2));
    await reel.run(6);
    reel.mark('deliveries land mid-change');
    await land(
      page,
      w,
      'deliveries',
      () => (w.deliveries = deliveries(90, 'v3')),
    );
    await settle(reel);
    reel.mark('deliveries go out and land');
    await land(
      page,
      w,
      'deliveries',
      () => (w.deliveries = deliveries(90, 'v4', true)),
    );
    await settle(reel);
    reel.mark('cut to board');
    await land(page, w, 'show', () => (w.shot = show('board')));
    await settle(reel);
  });

  test(`sweep marks ${tag}`, async ({ page }) => {
    test.setTimeout(1_800_000);
    const w = new World(locale);
    w.shot = show('team', { team: 1003 });
    await open(page, w);
    const reel = new Reel(page, `sweep-marks-${tag}`);
    reel.mark('load team');
    await settle(reel);
    reel.mark('working mark comes');
    w.working = [1003];
    await page.clock.runFor(21_000);
    await page.evaluate(
      () =>
        new Promise((r) =>
          requestAnimationFrame(() => requestAnimationFrame(r)),
        ),
    );
    await settle(reel);
    reel.mark('working mark goes');
    w.working = [];
    await page.clock.runFor(41_000);
    await page.evaluate(
      () =>
        new Promise((r) =>
          requestAnimationFrame(() => requestAnimationFrame(r)),
        ),
    );
    await settle(reel);
    reel.mark('replay mark');
    await land(page, w, 'show', () => {
      w.shot = {
        ...show('replay', { team: 1003, verdict_at_ms: NOW - 10_000 }, 7),
        aired: {
          team: 1003,
          verdict_at_ms: NOW - 10_000,
          why: { key: 'first-solve', team: 1003, problem: 'C' },
          at_ms: NOW - 2_000,
        },
        replay: { at_ms: NOW - 1_000, back: { scene: 'board', params: {} } },
      };
    });
    await settle(reel);
    reel.mark('replay ends, back to team');
    await land(page, w, 'show', () => (w.shot = show('team', { team: 1003 })));
    await settle(reel);
    reel.mark('back to board');
    await land(page, w, 'show', () => (w.shot = show('board')));
    await settle(reel);
  });
}

// Seeded controls for the flourish windows: the ticker and the award card
// each played in one frame must be caught.
const INSTANT = (selectors: string) =>
  `${selectors} { animation-timing-function: steps(1, start) !important; }`;

test('flourish control: ticker in one frame', async ({ page }) => {
  test.setTimeout(1_800_000);
  const w = new World('en');
  await open(page, w);
  await page.addStyleTag({
    content: INSTANT('.bc-screen :is(.ticker, .tc .runs) .item'),
  });
  const reel = new Reel(page, 'control-ticker');
  reel.mark('load');
  await settle(reel);
  // The ticker fades in with its first run; the second opens its row.
  reel.mark('first run shows the ticker');
  await land(page, w, 'runs', () => run(w, 6000, 8, 'Accepted'));
  await settle(reel);
  reel.mark('run in ticker');
  await land(page, w, 'runs', () => run(w, 6001, 9, 'Accepted'));
  await settle(reel);
});

test('flourish control: award in one frame', async ({ page }) => {
  test.setTimeout(1_800_000);
  const w = new World('en');
  const name = anonymous('en');
  const base = ceremony({ placed: 200 });
  const rows = base.rows.map((r, i) => ({ ...r, display_name: name(i) }));
  w.shot = show('ceremony');
  w.feed = {
    ...base,
    rows,
    focus: { user_id: rows[0]!.user_id, moment: 'placed' },
  };
  await open(page, w);
  await page.addStyleTag({
    content: INSTANT(
      '.bc-screen .layer, .bc-screen .fs.award, .bc-screen .fs.award .letter',
    ),
  });
  const reel = new Reel(page, 'control-award');
  reel.mark('load');
  await settle(reel);
  reel.mark('award');
  const winner = {
    ...rows[0]!,
    award: {
      id: 'first',
      tier: 1,
      label_key: 'studio.console.scenes.ceremony',
    },
  };
  await land(
    page,
    w,
    'ceremony',
    () =>
      (w.feed = {
        ...base,
        rows: [winner, ...rows.slice(1)],
        focus: { user_id: winner.user_id, moment: 'awarded' },
      }),
  );
  await settle(reel);
});

test('list control: latest runs open in one frame', async ({ page }) => {
  test.setTimeout(1_800_000);
  const w = new World('en');
  w.shot = show('team', { team: 1003 });
  await open(page, w);
  await page.addStyleTag({
    content: '.bc-screen .reveal { transition: none !important; }',
  });
  const reel = new Reel(page, 'control-list');
  reel.mark('load team');
  await settle(reel);
  reel.mark('a run lands');
  await land(page, w, 'runs', () => run(w, 6100, 3, 'Accepted'));
  await settle(reel);
});

test('glow control: a glow reaching past the edge', async ({ page }) => {
  test.setTimeout(1_800_000);
  const w = new World('en');
  await open(page, w);
  await page.addStyleTag({
    content:
      '.bc-screen .board .row:is(.flying, .lifted) { box-shadow: 0 0 120px 60px #a040ff !important; }',
  });
  const reel = new Reel(page, 'control-glow');
  reel.mark('load');
  await settle(reel);
  reel.mark('a climb wholly out of view');
  await land(page, w, 'board', () => solve(w, 50, 44));
  await settle(reel);
});

/** The floor map as a team climbs onto the podium, pushing the third team
    off it: each seat's rank and name trade places. With `style`, the
    seeded control. */
async function podiumReel(page: Page, name: string, style?: string) {
  const w = new World('en');
  const map = instantiate(
    TEMPLATES.find((x) => x.id === 'floor')!,
    words('en'),
  )!;
  map.blocks.find((b) => b.kind === 'floor')!.props.room = 'Hall A';
  w.slates[8] = { id: 8, name: 'floor', version: 1, slate: map };
  w.shot = show('slate', { slate: 8, version: 1 });
  await open(page, w);
  if (style) await page.addStyleTag({ content: style });
  const reel = new Reel(page, name);
  reel.mark('load floor map');
  await settle(reel);
  reel.mark('a team climbs onto the podium');
  await land(page, w, 'board', () => solve(w, 8, 2));
  await settle(reel);
  reel.mark('another climbs past it');
  await land(page, w, 'board', () => solve(w, 9, 1));
  await settle(reel);
}

test('floor map: seats reaching and leaving the podium', async ({ page }) => {
  test.setTimeout(1_800_000);
  await podiumReel(page, 'floor-podium');
});

test('floor control: a seat reaching the podium in one frame', async ({
  page,
}) => {
  test.setTimeout(1_800_000);
  await podiumReel(
    page,
    'control-floor-podium',
    INSTANT('.bc-screen .bc-floor .lead > .face'),
  );
});

/** The floor map with every delivery on its way, then landed: each mark's
    pulsing ring fades where it stands. With `style`, the seeded control. */
async function handedReel(page: Page, name: string, style?: string) {
  const w = new World('en');
  const map = instantiate(
    TEMPLATES.find((x) => x.id === 'floor')!,
    words('en'),
  )!;
  Object.assign(map.blocks.find((b) => b.kind === 'floor')!.props, {
    room: 'Hall A',
    deliveries: DESK,
    desk_row: 1,
    desk_col: 1,
  });
  w.slates[8] = { id: 8, name: 'floor', version: 1, slate: map };
  w.shot = show('slate', { slate: 8, version: 1 });
  const all = (version: string, state: 'out' | 'handed') => ({
    version,
    colors: {},
    deliveries: (w.live.rows as Rows).slice(0, 60).flatMap((row) =>
      row.cells
        .flatMap((c, j) =>
          c.status === 'solved'
            ? [
                {
                  user_id: row.user_id,
                  problem_id: w.live.problems[j]!.id,
                  state,
                },
              ]
            : [],
        )
        .slice(0, 2),
    ),
  });
  w.deliveries = all('v1', 'out');
  await open(page, w);
  if (style) await page.addStyleTag({ content: style });
  const reel = new Reel(page, name);
  reel.mark('load floor map, balloons on their way');
  await settle(reel);
  // On to the height of the pulse (its delay and half its 1.6 s), so the
  // balloons land with every ring at its widest.
  const at = await page.evaluate(() =>
    Math.max(
      ...document
        .getAnimations()
        .filter((a) => (a as CSSAnimation).animationName === 'bc-floor-pulse')
        .map((a) => Number(a.currentTime ?? 0)),
    ),
  );
  await reel.run(
    Math.round(((((1_100 - at) % 1_600) + 1_600) % 1_600) / (1000 / 60)),
  );
  reel.mark('the balloons land');
  await land(page, w, 'deliveries', () => (w.deliveries = all('v2', 'handed')));
  await settle(reel);
}

test('floor map: balloons landing mid-pulse', async ({ page }) => {
  test.setTimeout(1_800_000);
  await handedReel(page, 'floor-handed');
});

test('floor control: a pulse cut off as its balloon lands', async ({
  page,
}) => {
  test.setTimeout(1_800_000);
  await handedReel(
    page,
    'control-floor-handed',
    // The mark itself pulses while out, and the pulse is dropped as it lands.
    `.bc-screen .bc-floor .marks i::after { display: none !important; }
     .bc-screen .bc-floor .marks i[data-state='out'] { animation: bc-fade-in var(--bc-base) var(--bc-ease-io) both, bc-floor-pulse 1.6s ease-in-out var(--bc-base) infinite !important; }`,
  );
});

test('slate control: a cut between slates in one frame', async ({ page }) => {
  test.setTimeout(1_800_000);
  const w = new World('en');
  const t = words('en');
  w.slates[7] = {
    id: 7,
    name: 'slate',
    version: 2,
    slate: instantiate(TEMPLATES[0]!, t),
  };
  w.slates[8] = {
    id: 8,
    name: 'floor',
    version: 1,
    slate: instantiate(TEMPLATES.find((x) => x.id === 'floor')!, t)!,
  };
  w.shot = show('slate', { slate: 7, version: 2 });
  await open(page, w);
  await page.addStyleTag({ content: INSTANT('.bc-screen .scene') });
  const reel = new Reel(page, 'control-slate-cut');
  reel.mark('load slate');
  await settle(reel);
  reel.mark('cut to floor map');
  await land(
    page,
    w,
    'show',
    () => (w.shot = show('slate', { slate: 8, version: 1 })),
  );
  await settle(reel);
});

/** A slate that two reads could not get, read in the end, then updated on
    air: the text hold stands in for it, and each dissolves into the next. */
async function lateReel(page: Page, name: string, css?: string) {
  const w = new World('en');
  const t = words('en');
  const slate = (version: number, id: string) => ({
    id: 7,
    name: 'slate',
    version,
    slate: instantiate(TEMPLATES.find((x) => x.id === id)!, t)!,
  });
  w.slates[7] = new ErrorReply(503, { code: 'UNAVAILABLE', message: '' });
  await open(page, w);
  if (css) await page.addStyleTag({ content: css });
  const reel = new Reel(page, name);
  const drawn = (selector: string) =>
    expect(page.locator(`.bc-screen .scene.in ${selector}`)).toHaveCount(1, {
      timeout: 20_000,
    });
  reel.mark('load board');
  await settle(reel);
  reel.mark('cut to a slate that cannot be read');
  await land(
    page,
    w,
    'show',
    () => (w.shot = show('slate', { slate: 7, version: 2 })),
  );
  await drawn('.hold');
  await settle(reel);
  reel.mark('the slate is read');
  w.slates[7] = slate(2, TEMPLATES[0]!.id);
  await drawn('.bc-slate');
  await settle(reel);
  reel.mark('updated on air');
  w.slates[7] = slate(3, 'floor');
  await land(
    page,
    w,
    'show',
    () => (w.shot = show('slate', { slate: 7, version: 3 })),
  );
  await drawn('.bc-floor');
  await settle(reel);
}

test('slate: read late, then updated on air', async ({ page }) => {
  test.setTimeout(1_800_000);
  await lateReel(page, 'slate-late');
});

test('slate control: read late, then updated, each in one frame', async ({
  page,
}) => {
  test.setTimeout(1_800_000);
  await lateReel(page, 'control-slate-late', INSTANT('.bc-screen .scene'));
});

test('floor control: a ring that thins in one frame as its balloon lands', async ({
  page,
}) => {
  test.setTimeout(1_800_000);
  await handedReel(
    page,
    'control-floor-ring',
    // The ring drawn as the mark's own border, its width eased to nothing:
    // a border width draws in whole pixels, so the ring thins in steps.
    `.bc-screen .bc-floor .marks i::before { display: none !important; }
     .bc-screen .bc-floor .marks i { border: 0 solid var(--bc-run, var(--bc-paper)); transition: background-color var(--bc-base) var(--bc-ease-io), border-width var(--bc-base) var(--bc-ease-io) !important; }
     .bc-screen .bc-floor .marks i[data-state='out'] { border-width: max(2px, calc(var(--bc-mark) * 0.18)); }`,
  );
});

// On-air team feeds with small copies (on-demand feeds): no layer of a slot
// comes or goes in one frame. The relay here sends still pictures, so a
// layer's fade is the only change: the full feed a sharp grid with text,
// its small copy the same picture at 64×36. Each reel logs, a frame at a
// time, what each video on screen decodes (`videos.tsv`), so a
// change inside a picture can be told from a change of layers.

/** What the still relay does with an offer for `path`: refuses it, or
    answers once `wait` settles. */
interface StillRelay {
  refuse: (path: string) => boolean;
  wait?: (path: string) => Promise<void> | undefined;
}

/** Serves the relay from still pictures, as `how` says. The page's
    sessions are in `window.__still.peers`, by session path. */
const serveStill = (how: StillRelay) => async (page: Page) => {
  const cors = {
    'Access-Control-Allow-Origin': '*',
    'Access-Control-Allow-Methods': 'POST, DELETE',
    'Access-Control-Allow-Headers': 'Content-Type, Authorization',
    'Access-Control-Expose-Headers': 'Location',
  };
  let n = 0;
  await page.route(`${RELAY}/**`, async (route, request) => {
    if (request.method() !== 'POST')
      return route.fulfill({ status: 204, headers: cors });
    const path = new URL(request.url()).pathname;
    if (how.refuse(path)) return route.fulfill({ status: 503, headers: cors });
    await how.wait?.(path);
    const session = `/session/${++n}`;
    const answer = await page.evaluate(
      async ({ offer, thumb, who, session }) => {
        const host = window as unknown as {
          __still?: {
            streams: Record<string, MediaStream>;
            peers: Map<string, RTCPeerConnection>;
          };
        };
        host.__still ??= { streams: {}, peers: new Map() };
        const kind = `${who} ${thumb ? 'thumb' : 'full'}`;
        if (!host.__still.streams[kind]) {
          const [w, h] = thumb ? [64, 36] : [1280, 720];
          const canvas = document.createElement('canvas');
          canvas.width = w;
          canvas.height = h;
          const g = canvas.getContext('2d')!;
          const draw = () => {
            const grad = g.createLinearGradient(0, 0, w, h);
            grad.addColorStop(0, '#1d4ed8');
            grad.addColorStop(1, '#f59e0b');
            g.fillStyle = grad;
            g.fillRect(0, 0, w, h);
            g.strokeStyle = 'rgba(255,255,255,0.6)';
            g.lineWidth = w / 320;
            for (let x = 0; x <= w; x += w / 16) {
              g.beginPath();
              g.moveTo(x, 0);
              g.lineTo(x, h);
              g.stroke();
            }
            for (let y = 0; y <= h; y += h / 9) {
              g.beginPath();
              g.moveTo(0, y);
              g.lineTo(w, y);
              g.stroke();
            }
            g.fillStyle = '#fff';
            g.font = `bold ${h / 6}px sans-serif`;
            g.fillText('int main() { solve(); }', w / 16, h / 2);
            // Whose picture it is, so a wrong team on air shows.
            g.fillText(who, w / 16, (h * 3) / 4);
          };
          draw();
          setInterval(draw, 100);
          host.__still.streams[kind] = canvas.captureStream(10);
        }
        const stream = host.__still.streams[kind]!;
        const peer = new RTCPeerConnection();
        host.__still.peers.set(session, peer);
        for (const track of stream.getTracks()) {
          // Sent at its own size from the first frame: left to itself the
          // encoder starts small and steps the size up as the link proves
          // itself, which a real relay passing a machine's stream on never
          // does, and each step sharpens the picture in one frame.
          const sender = peer.addTrack(track, stream);
          const params = sender.getParameters();
          await sender.setParameters({
            ...params,
            degradationPreference: 'maintain-resolution',
          } as RTCRtpSendParameters);
        }
        await peer.setRemoteDescription({ type: 'offer', sdp: offer });
        await peer.setLocalDescription(await peer.createAnswer());
        await new Promise<void>((done) => {
          if (peer.iceGatheringState === 'complete') return done();
          peer.onicegatheringstatechange = () => {
            if (peer.iceGatheringState === 'complete') done();
          };
        });
        return peer.localDescription!.sdp;
      },
      {
        offer: request.postData() ?? '',
        thumb: path.includes('-thumb/'),
        who: path.split('/')[2] ?? '',
        session,
      },
    );
    sessions.set(session, path);
    return route.fulfill({
      status: 201,
      headers: {
        ...cors,
        'Content-Type': 'application/sdp',
        Location: session,
      },
      body: answer,
    });
  });
};
/** Each session the still relay answered, with its feed's path. */
const sessions = new Map<string, string>();

/** Ends every session of feeds whose path ends in `suffix`. */
async function drop(page: Page, suffix: string) {
  const ids = [...sessions].flatMap(([id, path]) =>
    path.endsWith(suffix) ? [id] : [],
  );
  await page.evaluate((ids) => {
    const still = (
      window as unknown as {
        __still: { peers: Map<string, RTCPeerConnection> };
      }
    ).__still;
    for (const id of ids) still.peers.get(id)?.close();
  }, ids);
}

/** A reel of the program screen that also logs, each frame, what each
    video on screen decodes (by slot, 0 the focus): its size, and the frame size, frames
    decoded and last QP its receiver reports. */
class FeedReel extends Reel {
  private rows: string[] = [
    'frame\tvideo\tclass\topacity\tvideoWidth\tvideoHeight\tframeWidth\tframeHeight\tframesDecoded\tqpSum',
  ];
  private readonly feedPage: Page;
  constructor(page: Page, name: string) {
    super(page, name);
    this.feedPage = page;
  }
  override async shoot() {
    const n = this.n;
    const videos = await this.feedPage.evaluate(async () => {
      const slots = Array.from(document.querySelectorAll('.bc-screen .feed'));
      const pcs = (window as unknown as { __pcs?: RTCPeerConnection[] }).__pcs;
      const out: string[][] = [];
      for (const [i, video] of slots.flatMap((slot, i) =>
        Array.from(slot.querySelectorAll('video')).map((v) => [i, v] as const),
      )) {
        const track = (
          video.srcObject as MediaStream | null
        )?.getVideoTracks()[0];
        let stats: Record<string, number> = {};
        const pc = pcs?.find((p) =>
          p.getReceivers().some((r) => r.track.id === track?.id),
        );
        if (pc && pc.connectionState !== 'closed') {
          (await pc.getStats()).forEach((report: Record<string, unknown>) => {
            if (report.type === 'inbound-rtp' && report.kind === 'video')
              stats = report as Record<string, number>;
          });
        }
        out.push([
          `${i}:${video.classList.contains('full') ? 'full' : 'small'}`,
          video.className,
          getComputedStyle(video).opacity,
          String(video.videoWidth),
          String(video.videoHeight),
          String(stats.frameWidth ?? ''),
          String(stats.frameHeight ?? ''),
          String(stats.framesDecoded ?? ''),
          String(stats.qpSum ?? ''),
        ]);
      }
      return out;
    });
    for (const v of videos) this.rows.push([n, ...v].join('\t'));
    writeFileSync(join(this.dir, 'videos.tsv'), this.rows.join('\n') + '\n');
    await super.shoot();
  }
}

/** Keeps every receiving peer the page opens, for its stats. */
async function keepPeers(page: Page) {
  await page.addInitScript(() => {
    const Native = window.RTCPeerConnection;
    const pcs: RTCPeerConnection[] = [];
    (window as unknown as { __pcs: RTCPeerConnection[] }).__pcs = pcs;
    window.RTCPeerConnection = class extends Native {
      constructor(config?: RTCConfiguration) {
        super(config);
        pcs.push(this);
      }
    } as typeof RTCPeerConnection;
  });
}

const FULL = '/u1003/screen/whep';
const SMALL = '/u1003/screen-thumb/whep';
const focusState = (page: Page) =>
  page.locator('.bc-screen .feed').first().getAttribute('data-state');
/** Waits, in real time, until `when` holds. */
const once = async (when: () => boolean) => {
  await expect.poll(when, { timeout: 60_000 }).toBe(true);
};

/** Seeded breaks for the feed reels: each layer drawn in one frame. */
const POP = {
  full: '.bc-screen .feed video.full { transition: none !important; }',
  small: '.bc-screen .feed video.small { transition: none !important; }',
  still: '.bc-screen .feed canvas.still { transition: none !important; }',
};

// A cut to a team whose full screen is cold: the photo, the small copy
// fading in over it once the full feed is late, then the full feed fading
// in over the small copy once it warms.
for (const locale of LOCALES) {
  const tag = locale === 'en' ? 'en' : 'zh';
  for (const control of tag === 'en' ? [false, true] : [false]) {
    test(`feed: cold cut ${tag}${control ? ' control' : ''}`, async ({
      page,
    }) => {
      test.setTimeout(1_800_000);
      const w = new World(locale);
      let warm = false;
      await keepPeers(page);
      await open(
        page,
        w,
        serveStill({ refuse: (path) => path.endsWith(FULL) && !warm }),
      );
      if (control) await page.addStyleTag({ content: POP.full });
      const reel = new FeedReel(
        page,
        control ? 'control-feed-cold-pop' : `feed-cold-${tag}`,
      );
      reel.mark('load board');
      await settle(reel);
      reel.mark('cut to a cold team');
      await land(
        page,
        w,
        'show',
        () => (w.shot = show('team', { team: 1003 })),
      );
      await reel.until(async () => (await focusState(page)) === 'small');
      reel.mark('small copy on air, full feed cold');
      await reel.run(30);
      reel.mark('full feed warms and fades in');
      warm = true;
      await reel.until(async () => (await focusState(page)) === 'playing');
      await settle(reel);
      await reel.run(120);
      reel.mark('cut back to board');
      await land(page, w, 'show', () => (w.shot = show('board')));
      await settle(reel);
      await page.unrouteAll({ behavior: 'ignoreErrors' });
    });
  }
}

// A warm team whose full feed plays before its small copy would be shown:
// the photo, then the full feed fading in over it, the small copy never
// shown. The full feed answers once the cut has settled, so its fade is not
// hidden under the scene's own.
for (const control of [false, true]) {
  test(`feed: warm cut, full first${control ? ' control' : ''}`, async ({
    page,
  }) => {
    test.setTimeout(1_800_000);
    const w = new World('en');
    let cutIn = false;
    let fullPlays = false;
    await keepPeers(page);
    await open(
      page,
      w,
      serveStill({
        refuse: () => false,
        wait: (path) =>
          path.endsWith(FULL)
            ? once(() => cutIn)
            : path.endsWith(SMALL)
              ? once(() => fullPlays)
              : undefined,
      }),
    );
    if (control) await page.addStyleTag({ content: POP.full });
    const reel = new FeedReel(
      page,
      control ? 'control-feed-warm-full-pop' : 'feed-warm-full-en',
    );
    reel.mark('load board');
    await settle(reel);
    reel.mark('cut to a warm team, photo first');
    await land(page, w, 'show', () => (w.shot = show('team', { team: 1003 })));
    await settle(reel);
    reel.mark('full feed plays and fades in over the photo');
    cutIn = true;
    await reel.until(async () => {
      fullPlays = (await focusState(page)) === 'playing';
      return fullPlays;
    });
    await settle(reel);
    await reel.run(120);
    reel.mark('cut back to board');
    await land(page, w, 'show', () => (w.shot = show('board')));
    await settle(reel);
    await page.unrouteAll({ behavior: 'ignoreErrors' });
  });
}

// The cut to a warm team, by what the page played early: that team, whose
// screen and webcam are on from the scene's first frame; nothing; another
// team; or another team until a moment before the cut. No frame shows
// another team or a jump. The still relay answers between two frames, so a
// feed asked for at the cut is on almost at once: these reels say nothing
// of how much sooner an early feed is.
for (const { name, plays, turnsTo } of [
  { name: 'early', plays: 1003, turnsTo: null },
  { name: 'not-early', plays: null, turnsTo: null },
  { name: 'other-early', plays: 1005, turnsTo: null },
  { name: 'just-turned', plays: 1005, turnsTo: 1003 },
]) {
  test(`feed: warm cut, ${name}`, async ({ page }) => {
    test.setTimeout(1_800_000);
    const w = new World('en');
    const board = (team: number | null): Show => ({
      ...show('board'),
      next: team === null ? null : { scene: 'team', teams: [team] },
    });
    w.shot = board(plays);
    await keepPeers(page);
    await open(page, w, serveStill({ refuse: () => false }));
    const reel = new FeedReel(page, `feed-warm-${name}-en`);
    reel.mark('load board');
    await settle(reel);
    await expect
      .poll(() =>
        page
          .locator('video.bc-early')
          .evaluateAll(
            (all) =>
              all.filter((v) => (v as HTMLVideoElement).videoWidth > 0).length,
          ),
      )
      .toBe(plays ? 2 : 0);
    if (turnsTo) {
      reel.mark('preview turns to the team');
      await land(page, w, 'show', () => (w.shot = board(turnsTo)));
      await reel.run(3);
    }
    reel.mark('cut to the team');
    await land(page, w, 'show', () => (w.shot = show('team', { team: 1003 })));
    await reel.until(async () => (await focusState(page)) === 'playing');
    await settle(reel);
    await reel.run(60);
    reel.mark('cut back to board');
    await land(page, w, 'show', () => (w.shot = board(plays)));
    await settle(reel);
    await page.unrouteAll({ behavior: 'ignoreErrors' });
  });
}

// A warm team whose small copy plays first: the photo, the small copy
// fading in over it, then the full feed fading in over the small copy. The
// small copy answers once the cut has settled, so its fade is not hidden
// under the scene's own, and the full feed once the small copy plays.
for (const control of [false, true]) {
  test(`feed: warm cut, small first${control ? ' control' : ''}`, async ({
    page,
  }) => {
    test.setTimeout(1_800_000);
    const w = new World('en');
    let cutIn = false;
    let smallIn = false;
    await keepPeers(page);
    await open(
      page,
      w,
      serveStill({
        refuse: () => false,
        wait: (path) =>
          path.endsWith(SMALL)
            ? once(() => cutIn)
            : path.endsWith(FULL)
              ? once(() => smallIn)
              : undefined,
      }),
    );
    if (control) await page.addStyleTag({ content: POP.small });
    const reel = new FeedReel(
      page,
      control ? 'control-feed-warm-small-pop' : 'feed-warm-small-en',
    );
    reel.mark('load board');
    await settle(reel);
    reel.mark('cut to a warm team, photo first');
    await land(page, w, 'show', () => (w.shot = show('team', { team: 1003 })));
    await settle(reel);
    reel.mark('small copy plays and fades in over the photo');
    cutIn = true;
    await reel.until(async () => (await focusState(page)) === 'small');
    await settle(reel);
    reel.mark('full feed answers and fades in over the small copy');
    smallIn = true;
    await reel.until(async () => (await focusState(page)) === 'playing');
    await settle(reel);
    await reel.run(120);
    reel.mark('cut back to board');
    await land(page, w, 'show', () => (w.shot = show('board')));
    await settle(reel);
    await page.unrouteAll({ behavior: 'ignoreErrors' });
  });
}

// The full feed on air drops: its last picture holds, then fades over the
// small copy (or the photo, if the small copy is slow); the full feed comes
// back and fades in over it.
for (const control of [false, true]) {
  test(`feed: full feed drops on air${control ? ' control' : ''}`, async ({
    page,
  }) => {
    test.setTimeout(1_800_000);
    const w = new World('en');
    w.shot = show('team', { team: 1003 });
    let down = false;
    await keepPeers(page);
    await open(
      page,
      w,
      serveStill({ refuse: (path) => path.endsWith(FULL) && down }),
    );
    if (control) await page.addStyleTag({ content: POP.still });
    const reel = new FeedReel(
      page,
      control ? 'control-feed-drop-cut' : 'feed-drop-en',
    );
    reel.mark('load team, full feed on air');
    await reel.until(async () => (await focusState(page)) === 'playing');
    await settle(reel);
    reel.mark('full feed drops');
    down = true;
    await drop(page, FULL);
    await reel.until(async () => (await focusState(page)) === 'small');
    await settle(reel);
    await reel.run(60);
    reel.mark('full feed back');
    down = false;
    await reel.until(async () => (await focusState(page)) === 'playing');
    await settle(reel);
    await reel.run(60);
    await page.unrouteAll({ behavior: 'ignoreErrors' });
  });
}
