// The runner page's list logic: what a tap shows before the server answers,
// how urgent a wait reads, and which balloons another runner got to first.
import assert from 'node:assert/strict';
import { test } from 'node:test';

import type { Balloon, Line, Page, Problem, TeamCard } from '../types.ts';
import {
  colorClashes,
  dropItems,
  freeColors,
  minutesSince,
  missedOutcomes,
  roomIn,
  settingsShown,
  waitTone,
  withDraft,
  withMine,
} from './board.ts';
import { contestIdOf } from './contest-route.ts';
import { contrast, inkOn, PALETTE, paletteKey } from './palette.ts';

const problem = (problem_id: number, label: string, color: string | null) =>
  ({
    problem_id,
    label,
    title: `Problem ${label}`,
    color,
    color_name: null,
  }) satisfies Problem;

const balloon = (
  user_id: number,
  problem_id: number,
  extra: Partial<Balloon> = {},
): Balloon => ({
  user_id,
  problem_id,
  state: 'waiting',
  solved_at: 100,
  first_solve: false,
  runner_id: null,
  runner_name: null,
  claimed_at: null,
  delivered_at: null,
  ...extra,
});

const card = (user_id: number, problems: number[]): TeamCard => ({
  user_id,
  team: null,
  balloons: problems.map((p) => balloon(user_id, p)),
  oldest: 100,
  has: [],
});

function page<T>(data: T[], total = data.length): Page<T> {
  return {
    data,
    pagination: { page: 1, per_page: 20, total, total_pages: 1 },
  };
}

test('a tap takes the balloons off a card, and the card once it is empty', () => {
  const before = page([card(1, [1, 2]), card(2, [1])], 30);
  const after = dropItems(before, [
    { user_id: 1, problem_id: 2 },
    { user_id: 2, problem_id: 1 },
  ]);
  assert.deepEqual(
    after.data.map((c) => [c.user_id, c.balloons.map((b) => b.problem_id)]),
    [[1, [1]]],
  );
  assert.equal(after.pagination.total, 29, 'one card left the list');
  assert.equal(dropItems(before, []), before);
  assert.equal(
    dropItems(before, [{ user_id: 5, problem_id: 1 }]),
    before,
    'a balloon not on the page changes nothing',
  );
});

test('a tap takes a line off the desk list', () => {
  const line = (user_id: number): Line => ({
    ...balloon(user_id, 1),
    team: null,
    reason: null,
    removed_problem: null,
  });
  const after = dropItems(page([line(1), line(2)]), [
    { user_id: 1, problem_id: 1 },
  ]);
  assert.deepEqual(
    after.data.map((l) => l.user_id),
    [2],
  );
  assert.equal(after.pagination.total, 1);
});

test('a wait turns amber at 5 minutes and red at 10', () => {
  assert.equal(minutesSince(null, 1000), 0);
  assert.equal(minutesSince(1000, 900), 0, 'a clock ahead is no wait');
  assert.equal(minutesSince(0, 299), 4);
  assert.equal(waitTone(4), 'ok');
  assert.equal(waitTone(5), 'warn');
  assert.equal(waitTone(10), 'late');
});

test('problems sharing a color are flagged, whatever its case', () => {
  const clashes = colorClashes([
    problem(1, 'A', '#E53935'),
    problem(2, 'B', '#e53935'),
    problem(3, 'C', '#1e88e5'),
    problem(4, 'D', null),
  ]);
  assert.deepEqual(
    clashes.map((g) => g.map((p) => p.label)),
    [['A', 'B']],
  );
});

test('the colors to fill with are the palette ones no problem has', () => {
  const free = freeColors([
    problem(1, 'A', '#E53935'),
    problem(2, 'B', '#123456'),
    problem(3, 'C', null),
  ]);
  assert.equal(free.length, PALETTE.length - 1);
  assert.ok(!free.includes('#e53935'));
  const all = PALETTE.map((c, i) => problem(i, String(i), c.hex));
  assert.deepEqual(freeColors(all), []);
});

test('a claim another runner won is reported as missed', () => {
  const missed = missedOutcomes(
    'claim',
    [
      {
        user_id: 1,
        problem_id: 1,
        state: 'claimed',
        runner_id: 9,
        runner_name: 'me',
      },
      {
        user_id: 2,
        problem_id: 1,
        state: 'claimed',
        runner_id: 4,
        runner_name: 'Ann',
      },
    ],
    9,
  );
  assert.deepEqual(
    missed.map((o) => o.runner_name),
    ['Ann'],
  );
});

test('a delivery the desk marks for another runner is not missed', () => {
  const outcomes = [
    {
      user_id: 1,
      problem_id: 1,
      state: 'delivered' as const,
      runner_id: 4,
      runner_name: 'Ann',
    },
  ];
  assert.deepEqual(missedOutcomes('deliver', outcomes, 9, true), []);
  assert.equal(missedOutcomes('deliver', outcomes, 9).length, 1);
});

test('unsaved colors lie over what is saved now, and only they are saved', () => {
  const draft = new Map([
    [1, { color: '#e53935', color_name: null }],
    [2, { color: '#1e88e5', color_name: null }],
    [3, { color: null, color_name: null }],
  ]);
  const { shown, edited } = withDraft(
    [
      problem(1, 'A', '#e53935'),
      problem(2, 'B', null),
      problem(3, 'C', '#212121'),
      problem(4, 'D', '#ffffff'),
    ],
    draft,
  );
  assert.deepEqual(
    shown.map((p) => p.color),
    ['#e53935', '#1e88e5', null, '#ffffff'],
  );
  assert.deepEqual(
    edited.map((p) => p.problem_id),
    [2, 3],
    'one already saved as drafted is not sent',
  );
});

test('a remembered room is found however it is spelled', () => {
  assert.equal(roomIn(['Hall A', 'Hall B'], ' hall b'), 'Hall B');
  assert.equal(roomIn(['Hall A'], 'Hall B'), undefined);
});

test('the contest id comes from the page path', () => {
  assert.equal(contestIdOf('/contests/12/balloons'), 12);
  assert.equal(contestIdOf('/contests/12'), 12);
  assert.equal(contestIdOf('/contests/abc/balloons'), null);
  assert.equal(contestIdOf('/print-queue'), null);
});

test('palette colors are named, whatever the case of the code', () => {
  assert.equal(paletteKey('#E53935'), 'balloons.color.red');
  assert.equal(paletteKey('#123456'), null);
});

test('the label on every palette balloon has a contrast of at least 4.5', () => {
  assert.equal(PALETTE.length, 15);
  for (const { hex, key } of PALETTE) {
    const ratio = contrast(hex, inkOn(hex));
    assert.ok(ratio >= 4.5, `${key}: ${ratio.toFixed(2)}`);
  }
  assert.equal(inkOn('#212121'), '#ffffff');
  assert.equal(inkOn('#FDD835'), '#000000');
  assert.equal(Math.round(contrast('#000000', '#ffffff')), 21);
});

test('the label on any other color has a contrast of at least 4.5 too', () => {
  for (let v = 0; v < 256; v += 1) {
    const gray = `#${v.toString(16).padStart(2, '0').repeat(3)}`;
    assert.ok(contrast(gray, inkOn(gray)) >= 4.5, gray);
  }
});

test('undoing a delivery made by another runner is not reported as missed', () => {
  const missed = missedOutcomes(
    'undeliver',
    [
      {
        user_id: 1,
        problem_id: 1,
        state: 'claimed',
        runner_id: 4,
        runner_name: 'Ann',
      },
      {
        user_id: 2,
        problem_id: 1,
        state: null,
        runner_id: null,
        runner_name: null,
      },
    ],
    9,
  );
  assert.deepEqual(
    missed.map((o) => o.user_id),
    [2],
  );
});

test('the shared board takes what the caller carries from their own read', () => {
  const counts = {
    waiting: 2,
    waiting_teams: 2,
    held: 0,
    mine: 0,
    fetch: 3,
    mine_revoked: 0,
    out: 5,
    delivered: 1,
  };
  const board = withMine(
    {
      contest: { id: 1, title: 'Final', now: 0 },
      settings: { enabled: true, hold_last_minutes: 0, hold_saved: true },
      problems: [problem(1, 'A', '#ff0000')],
      rooms: [],
      counts,
      hold_from: null,
      participant_count: 4,
      unseated_count: 0,
      unseated: [],
      roomless_count: 0,
      roomless: [],
    },
    { me: 9, mine: 2, mine_revoked: 1, pickup: [{ problem_id: 1, count: 2 }] },
  );
  assert.equal(board.me, 9);
  assert.deepEqual(board.pickup, [{ problem_id: 1, count: 2 }]);
  // Out and fetch already count the caller's balloons with everyone's.
  assert.deepEqual(board.counts, { ...counts, mine: 2, mine_revoked: 1 });
});

test('what was saved shows until a board read has it, or was read well after it', () => {
  const old = { enabled: false, hold_last_minutes: 60, hold_saved: false };
  const settings = { enabled: true, hold_last_minutes: 30, hold_saved: true };
  const saved = { settings, at: 100 };
  const read = (now: number, shown: typeof old) => ({
    contest: { id: 1, title: 'Final', now },
    settings: shown,
  });
  assert.equal(settingsShown(read(90, old), null), old);
  // An answer from before the save, and one computed while it was written.
  assert.equal(settingsShown(read(90, old), saved), settings);
  assert.equal(settingsShown(read(100.5, old), saved), settings);
  // Someone else has changed it since.
  assert.equal(settingsShown(read(103, old), saved), old);
  const same = { ...settings };
  assert.equal(settingsShown(read(100.5, same), saved), same);
});
