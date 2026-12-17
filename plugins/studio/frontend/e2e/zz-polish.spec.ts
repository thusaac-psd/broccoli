// Scratch: renders every scene and slate across contest states and both
// locales for a visual polish pass. Not committed.
import { readFileSync } from 'node:fs';

import {
  expect,
  mockApi,
  NOW,
  type Page,
  test,
} from '../../../../packages/web/e2e/api';
import { instantiate, TEMPLATES } from '../src/slate/templates';
import {
  board,
  FEED,
  FLOOR,
  floor,
  runs,
  servePictures,
  SHOW,
  show,
} from './data';

const KEY = 'bk_e2e_secret';
const PAGE = `/screen/contests/1/program#key=${KEY}`;
const at = (path: string) => new RegExp(`^${path.replace(/[/.]/g, '\\$&')}$`);
const START = NOW - 60 * 60_000;
const END = START + 5 * 60 * 60_000;

type Board = ReturnType<typeof board>;
const STATES: Record<string, { feed: () => Board; time?: number }> = {
  live: { feed: () => board(false, { teams: 213 }) },
  frozen: {
    feed: () => board(true, { teams: 213 }),
    time: START + 4.5 * 60 * 60_000,
  },
  before: {
    feed: () => zero(board(false, { teams: 213 })),
    time: START - 25 * 60_000,
  },
  ended: { feed: () => board(true, { teams: 213 }), time: END + 10 * 60_000 },
  scored: {
    feed: () => {
      const b = board(false, { teams: 213, scored: true });
      b.problems = b.problems.map((p) => ({ ...p, max_score: 100 }));
      return b;
    },
  },
  zero: {
    feed: () => zero(board(false, { teams: 213 })),
    time: START + 5 * 60_000,
  },
  long: { feed: () => long(board(false, { teams: 213 })) },
  'thupc-early': { feed: () => tape('early'), time: START + 25 * 60_000 },
  'thupc-live': { feed: () => tape('live'), time: START + 239 * 60_000 },
  'thupc-frozen': { feed: () => tape('frozen'), time: START + 299 * 60_000 },
  'thupc-final': { feed: () => tape('final'), time: END + 30 * 60_000 },
};

// The THUPC 2027 preliminary's public board and runs at a minute, made by
// /tmp/thupc/gen/make.mjs from the anonymized export.
const tape = (name: string): Board =>
  JSON.parse(readFileSync(`/tmp/thupc/${name}-board.json`, 'utf8')) as Board;
const tapeRuns = (state: string) =>
  state.startsWith('thupc-')
    ? JSON.parse(readFileSync(`/tmp/thupc/${state.slice(6)}-runs.json`, 'utf8'))
    : null;

function zero(b: Board): Board {
  for (const row of b.rows) {
    row.cells = row.cells.map(() => ({ status: 'untried' }) as never);
    row.solved = 0;
    row.penalty_minutes = 0;
    row.rank = 1;
  }
  return b;
}

function long(b: Board): Board {
  const names = [
    'The Exceptionally Long Named University of Science and Technology Team One',
    '一支名字特别特别特别长的大学计算机科学与技术学院程序设计竞赛代表队伍',
    'Universidade Federal de Pernambuco — Centro de Informática',
    '北京航空航天大学计算机学院与软件学院联合代表队',
  ];
  b.rows.forEach((row, i) => {
    if (i % 3 === 0) row.display_name = names[i % names.length]!;
    if (i < 6) {
      row.solved = b.rows[0]!.solved;
      row.penalty_minutes = b.rows[0]!.penalty_minutes;
      row.rank = 1;
    }
  });
  return b;
}

// A team's own runs, as the server answers them: one run a try, from the
// team's board cells, newest first.
function teamRunsOf(feed: Board, team: number) {
  const row = feed.rows.find((r) => r.user_id === team);
  const out: Record<string, unknown>[] = [];
  let id = 9000;
  row?.cells.forEach((cell, j) => {
    const problem = feed.problems[j]!;
    const solvedAt = cell.solved_minute ?? 30 + j * 11;
    const tries = (cell.rejected ?? 0) + (cell.status === 'solved' ? 1 : 0);
    for (let k = 0; k < tries; k++) {
      const minute = Math.max(1, solvedAt - (tries - 1 - k) * 7);
      const ok = cell.status === 'solved' && k === tries - 1;
      out.push({
        id: id++,
        user_id: team,
        username: row.username,
        display_name: row.display_name,
        problem_id: problem.id,
        label: problem.label,
        contest_seconds: minute * 60,
        submitted_at_ms: START + minute * 60_000,
        status: 'judged',
        judged_at_ms: START + minute * 60_000 + 2000,
        accepted: ok,
        verdict: ok ? 'Accepted' : 'WrongAnswer',
        first_solve: ok && !!cell.first_solve,
        ...(cell.score !== undefined ? { score: ok ? cell.score : 0 } : {}),
      });
    }
    for (let k = 0; k < (cell.pending ?? 0); k++) {
      out.push({
        id: id++,
        user_id: team,
        username: row.username,
        display_name: row.display_name,
        problem_id: problem.id,
        label: problem.label,
        contest_seconds: 4.2 * 3600 + k * 60,
        submitted_at_ms: START + 4.2 * 3600_000,
        status: 'pending',
      });
    }
  });
  out.sort(
    (a, b) => (b.contest_seconds as number) - (a.contest_seconds as number),
  );
  return { held_back: feed.held_back, runs: out };
}

const SCENES: Record<string, (b: Board) => ReturnType<typeof show>> = {
  board: () => show('board', {}),
  'board-last': () => show('board', { page: 8 }),
  team: (b) => show('team', { team: b.rows[0]!.user_id }),
  'team-low': (b) => show('team', { team: b.rows[200]!.user_id }),
  split: (b) =>
    show('split', { teams: b.rows.slice(0, 4).map((r) => r.user_id) }),
  stats: () => show('stats', { problem: 'C' }),
  'first-solve': () => show('first-solve', { problem: 'A' }),
  paused: () =>
    show('paused', {
      reason: '第三机房断电，比赛暂停',
      note: 'Resuming shortly',
    }),
  'lower-third': () =>
    show('lower-third', { name: '王小明', role: 'Head judge · 裁判长' }),
  hold: () => show('hold', { text: 'We will be right back' }),
};

async function shoot(
  page: Page,
  locale: string,
  state: string,
  name: string,
  shot: unknown,
  slate: unknown,
  feed: Board,
  out: string,
) {
  await page.addInitScript((lang) => {
    if (lang !== 'en') localStorage.setItem('broccoli-locale', lang);
  }, locale);
  await page.setViewportSize({ width: 1920, height: 1080 });
  await mockApi(page, 'guest', {
    plugins: ['studio'],
    pluginRoutes: [
      ['GET', at(SHOW), () => shot],
      ['GET', at(`${FEED}/board`), () => feed],
      [
        'GET',
        at(`${FEED}/runs`),
        (url: URL) => {
          const team = url.searchParams.get('user_id');
          return team === null
            ? (tapeRuns(state) ?? runs(feed.held_back))
            : teamRunsOf(feed, Number(team));
        },
      ],
      ['GET', at(FLOOR), () => floor(213)],
      ...(slate
        ? ([
            [
              'GET',
              at(SHOW.replace(/\/show$/, '/slates/7')),
              () => ({ id: 7, name, version: 2, slate }),
            ],
          ] as const)
        : []),
    ] as never,
    dateFollowsClock: true,
  });
  await servePictures(page, KEY, new Set());
  const time = STATES[state]!.time;
  if (time !== undefined) await page.clock.setFixedTime(time);
  await page.goto(PAGE);
  await expect(page.locator('.bc-screen')).toBeVisible();
  await page.clock.runFor(3_000);
  await page.evaluate(() => document.fonts.ready);
  await page
    .locator('.bc-screen .scene')
    .evaluate((el) =>
      Promise.all(el.getAnimations().map((a) => a.finished)).then(() => {}),
    )
    .catch(() => {});
  await page.screenshot({ path: out });
}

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

const DIR = process.env.POLISH_DIR ?? '/tmp/polish';

for (const locale of ['en', 'zh-CN']) {
  for (const state of Object.keys(STATES)) {
    for (const [scene, make] of Object.entries(SCENES)) {
      test(`${locale} ${state} scene ${scene}`, async ({ page }) => {
        const feed = STATES[state]!.feed();
        await shoot(
          page,
          locale,
          state,
          scene,
          make(feed),
          null,
          feed,
          `${DIR}/${locale}/${state}/scene-${scene}.png`,
        );
      });
    }
    for (const template of TEMPLATES) {
      test(`${locale} ${state} slate ${template.id}`, async ({ page }) => {
        const feed = STATES[state]!.feed();
        const slate = instantiate(template, words(locale));
        await shoot(
          page,
          locale,
          state,
          template.id,
          show('slate', { slate: 7, version: 2 }),
          slate,
          feed,
          `${DIR}/${locale}/${state}/slate-${template.id}.png`,
        );
      });
    }
  }
}

// The leaders chart on the so-far slate, for the board-nits shots.
function tie4(b: Board): Board {
  const top = b.rows[0]!;
  b.rows.slice(0, 4).forEach((row) => {
    row.rank = 1;
    row.solved = top.solved;
    row.penalty_minutes = top.penalty_minutes;
  });
  return b;
}
const LEADER_STATES: Record<string, { feed: () => Board; time?: number }> = {
  frozen: STATES.frozen!,
  scored: STATES.scored!,
  tie4: {
    feed: () => tie4(board(true, { teams: 213 })),
    time: START + 4.5 * 60 * 60_000,
  },
};
for (const locale of ['en', 'zh-CN']) {
  for (const [state, made] of Object.entries(LEADER_STATES)) {
    test(`${locale} ${state} leaders chart`, async ({ page }) => {
      STATES[`leaders-${state}`] = made;
      const feed = made.feed();
      const template = TEMPLATES.find((t) => t.id === 'so-far')!;
      const base = instantiate(template, words(locale))!;
      const slate = {
        ...base,
        blocks: base.blocks.map((b) =>
          b.id === 'solves'
            ? { ...b, props: { chart: 'leaders' as const } }
            : b,
        ),
      };
      await shoot(
        page,
        locale,
        `leaders-${state}`,
        'so-far',
        show('slate', { slate: 7, version: 2 }),
        slate,
        feed,
        `${DIR}/leaders/${locale}-${state}.png`,
      );
    });
  }
}
