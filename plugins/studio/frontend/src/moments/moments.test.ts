import assert from 'node:assert/strict';
import { test } from 'node:test';

import type {
  BoardCell,
  BoardFeed,
  BoardRow,
  FeedRun,
  RunFeed,
} from '../feed/types.ts';
import {
  aboutToPass,
  contextOf,
  firstSolves,
  FREEZE_AHEAD_SECONDS,
  freezeSoon,
  FRESH_SECONDS,
  judging,
  JUDGING_FRESH_SECONDS,
  manyTries,
  moments,
  nextLeader,
  PER_KIND,
} from './moments.ts';

const untried: BoardCell = { status: 'untried' };
const solved: BoardCell = { status: 'solved', solved_minute: 10 };

function row(
  userId: number,
  rank: number,
  solvedCount: number,
  cells: BoardCell[],
  extra: Partial<BoardRow> = {},
): BoardRow {
  return {
    rank,
    user_id: userId,
    username: `t${userId}`,
    display_name: `Team ${userId}`,
    solved: solvedCount,
    cells,
    ...extra,
  };
}

function boardOf(rows: BoardRow[], extra: Partial<BoardFeed> = {}): BoardFeed {
  return {
    held_back: false,
    full: true,
    problems: ['A', 'B', 'C'].map((label, j) => ({ id: 100 + j, label })),
    rows,
    ...extra,
  };
}

function run(extra: Partial<FeedRun>): FeedRun {
  return {
    id: 1,
    user_id: 1,
    username: 't1',
    display_name: 'Team 1',
    problem_id: 100,
    label: 'A',
    contest_seconds: 600,
    submitted_at_ms: 0,
    status: 'judged',
    accepted: true,
    ...extra,
  };
}

const runsOf = (runs: FeedRun[]): RunFeed => ({ held_back: false, runs });

test('a first solve is news for ten minutes, once per problem', () => {
  const runs = runsOf([
    run({ id: 1, label: 'A', contest_seconds: 600, first_solve: true }),
    run({ id: 2, label: 'A', contest_seconds: 900, first_solve: true }),
    run({ id: 3, label: 'B', contest_seconds: 100, first_solve: true }),
    run({ id: 4, label: 'C', contest_seconds: 950 }),
    run({
      id: 5,
      label: 'C',
      contest_seconds: 960,
      first_solve: true,
      disqualified: true,
    }),
  ]);
  const found = firstSolves(runs, 1000);
  assert.deepEqual(
    found.map((m) => [m.problem, m.atSeconds]),
    [['A', 900]],
  );
  assert.deepEqual(found[0]?.shot, {
    scene: 'first-solve',
    params: { problem: 'A' },
  });
  assert.equal(firstSolves(runs, 900 + FRESH_SECONDS + 1).length, 0);
});

test('many tries on an unsolved problem: the top of the board first, then a run in judging', () => {
  const tried = (rejected: number, pending = 0): BoardCell => ({
    status: pending ? 'pending' : 'rejected',
    rejected,
    pending,
  });
  const board = boardOf([
    row(1, 1, 1, [solved, tried(2), untried]),
    row(2, 2, 1, [{ ...solved, rejected: 5 }, untried, untried]),
    row(3, 40, 0, [tried(7), tried(3, 1), untried]),
    row(4, 3, 1, [tried(3), solved, untried]),
    row(5, 41, 0, [tried(9), untried, untried], { disqualified: true }),
  ]);
  const found = manyTries(board);
  assert.deepEqual(
    found.map((m) => [m.team?.userId, m.problem, m.tries]),
    [
      [4, 'A', 3],
      [3, 'B', 3],
    ],
  );
});

test('a team with a run in judging passes the team above on as many solved', () => {
  const pending: BoardCell = { status: 'pending', pending: 1 };
  const board = boardOf([
    row(1, 1, 2, [solved, solved, untried]),
    row(2, 2, 2, [solved, solved, pending]),
    row(3, 3, 1, [solved, pending, untried]),
    row(4, 4, 1, [solved, untried, untried]),
  ]);
  const found = aboutToPass(board);
  assert.deepEqual(
    found.map((m) => [m.team?.userId, m.problem, m.passes]),
    [[2, 'C', 'Team 1']],
  );
  // A board of scores alone names no solved count: nothing to pass.
  const scores = boardOf(board.rows.map((r) => ({ ...r, solved: undefined })));
  assert.deepEqual(aboutToPass(scores), []);
});

test('only a few teams of a busy board are suggested at once', () => {
  const rows = Array.from({ length: 200 }, (_, i) =>
    row(i + 1, i + 1, 0, [
      { status: 'rejected', rejected: 3 + (i % 5) },
      untried,
      untried,
    ]),
  );
  assert.equal(manyTries(boardOf(rows)).length, PER_KIND);
});

test('the freeze is announced in the five minutes before it, never after', () => {
  const board = boardOf([], { holds_from_seconds: 3600 });
  assert.equal(freezeSoon(board, 3600 - FREEZE_AHEAD_SECONDS - 1), null);
  assert.equal(freezeSoon(board, 3600 - 90)?.minutes, 2);
  assert.equal(freezeSoon(board, 3600), null);
  assert.equal(freezeSoon({ ...board, held_back: true }, 3500), null);
});

test('a new leader is news only once the page saw another lead', () => {
  const lead = (userId: number) =>
    boardOf([row(userId, 1, 3, []), row(userId + 1, 2, 2, [])]);
  // The leader the page opens on is no news.
  let state = nextLeader(undefined, null, lead(1), 100);
  assert.deepEqual(state, { last: 1, change: null });
  state = nextLeader(state.last, state.change, lead(1), 200);
  assert.equal(state.change, null);
  state = nextLeader(state.last, state.change, lead(5), 300);
  assert.deepEqual(state.change, { userId: 5, name: 'Team 5', atSeconds: 300 });
  // A tie on top is no leader, and keeps the last change.
  const tie = boardOf([row(5, 1, 3, []), row(1, 1, 3, [])]);
  state = nextLeader(state.last, state.change, tie, 320);
  assert.equal(state.change?.userId, 5);

  const shown = (elapsed: number, board = lead(5)) =>
    moments({
      board,
      runs: null,
      elapsedSeconds: elapsed,
      leaderChange: state.change,
    }).filter((m) => m.kind === 'new-leader');
  assert.equal(shown(400).length, 1);
  assert.equal(shown(300 + FRESH_SECONDS + 1).length, 0);
  // Passed again since: no longer the story.
  assert.equal(shown(400, lead(1)).length, 0);
});

test('moments rank by kind, then weight, and a team in two stories keeps its better one', () => {
  const pending: BoardCell = { status: 'pending', pending: 1, rejected: 4 };
  const board = boardOf(
    [
      row(1, 1, 1, [solved, untried, untried]),
      row(2, 2, 1, [solved, pending, untried]),
    ],
    { holds_from_seconds: 1200 },
  );
  const found = moments({
    board,
    runs: runsOf([run({ first_solve: true, contest_seconds: 1000 })]),
    elapsedSeconds: 1000,
    leaderChange: null,
  });
  assert.deepEqual(
    found.map((m) => [m.kind, m.team?.userId]),
    [
      ['first-solve', 1],
      ['freeze-soon', undefined],
      ['about-to-pass', 2],
    ],
  );
});

test('a kind always outranks the kinds after it, however strong their story', () => {
  const tries: BoardCell = { status: 'pending', pending: 1, rejected: 9 };
  const waiting: BoardCell = { status: 'pending', pending: 1 };
  const board = boardOf([
    // The leader, nine tries on B with one in judging: a strong story.
    row(1, 1, 1, [solved, tries, untried]),
    // Far down the board, a run in judging that passes the team above.
    row(11, 11, 0, [untried, untried, untried]),
    row(12, 12, 0, [waiting, untried, untried]),
  ]);
  const found = moments({
    board,
    runs: null,
    elapsedSeconds: 1000,
    leaderChange: null,
  });
  assert.deepEqual(
    found.map((m) => [m.kind, m.team?.userId]),
    [
      ['about-to-pass', 12],
      ['many-tries', 1],
    ],
  );
});

test('a talking point carries when, where the team stands and how the problem goes', () => {
  const rejected: BoardCell = { status: 'rejected', rejected: 2 };
  const board = boardOf([
    row(1, 1, 2, [solved, solved, untried], { penalty_minutes: 90 }),
    row(2, 2, 1, [solved, rejected, untried], { penalty_minutes: 30 }),
    row(3, 3, 1, [solved, untried, untried], { penalty_minutes: 40 }),
  ]);
  const passing = {
    id: 'x',
    kind: 'many-tries' as const,
    weight: 0,
    team: { userId: 3, name: 'Team 3' },
    problem: 'B',
    shot: { scene: 'team', params: { team: 3 } },
  };
  assert.deepEqual(contextOf(passing, board), {
    rank: 3,
    above: { name: 'Team 2', gap: { by: 'minutes', count: 10 } },
    problem: { label: 'B', solved: 1, tried: 2, scored: false },
  });
  const first = { ...passing, kind: 'first-solve' as const, atSeconds: 600 };
  assert.deepEqual(
    contextOf({ ...first, team: { userId: 1, name: 'Team 1' } }, board),
    {
      atSeconds: 600,
      rank: 1,
      problem: { label: 'B', solved: 1, tried: 2, scored: false },
    },
  );
  // Without a board, only what the moment itself knows.
  assert.deepEqual(contextOf(first, null), { atSeconds: 600 });
});

test('on a scored board the facts are in points', () => {
  const scoredBoard: BoardFeed = {
    held_back: false,
    full: true,
    problems: [{ id: 1, label: 'A', max_score: 100 }],
    rows: [
      row(1, 1, 0, [{ status: 'solved', score: 100 }], { score: 300 }),
      row(2, 2, 0, [{ status: 'partial', score: 40 }], { score: 240 }),
    ],
  };
  const moment = {
    id: 'x',
    kind: 'many-tries' as const,
    weight: 0,
    team: { userId: 2, name: 'Team 2' },
    problem: 'A',
    shot: { scene: 'team', params: { team: 2 } },
  };
  assert.deepEqual(contextOf(moment, scoredBoard), {
    rank: 2,
    above: { name: 'Team 1', gap: { by: 'points', count: 60 } },
    problem: { label: 'A', solved: 1, tried: 2, scored: true },
  });
});

test('a top team’s run waiting for its result is news while it is fresh, and names no verdict in the freeze', () => {
  const board = boardOf([
    row(1, 1, 2, [solved, solved, untried]),
    row(2, 2, 1, [solved, untried, untried]),
    row(30, 30, 0, [untried, untried, untried]),
  ]);
  const runs: RunFeed = {
    held_back: false,
    runs: [
      run({
        id: 1,
        user_id: 2,
        status: 'pending',
        label: 'B',
        contest_seconds: 900,
      }),
      run({
        id: 2,
        user_id: 2,
        status: 'pending',
        label: 'C',
        contest_seconds: 950,
      }),
      run({
        id: 3,
        user_id: 1,
        status: 'pending',
        label: 'C',
        contest_seconds: 940,
      }),
      run({
        id: 4,
        user_id: 30,
        status: 'pending',
        label: 'A',
        contest_seconds: 950,
      }),
      run({
        id: 5,
        user_id: 1,
        status: 'judged',
        label: 'A',
        contest_seconds: 950,
      }),
    ],
  };
  const found = judging(runs, board, 1000);
  // The leader first; one run each, the newest; no team off the top.
  assert.deepEqual(
    found.map((m) => [m.kind, m.team?.userId, m.problem]),
    [
      ['judging', 1, 'C'],
      ['judging', 2, 'C'],
    ],
  );
  assert.deepEqual(
    judging(runs, board, 940 + JUDGING_FRESH_SECONDS + 1).map(
      (m) => m.team?.userId,
    ),
    [2],
  );
  const held = judging({ ...runs, held_back: true }, board, 1000);
  assert.deepEqual(
    held.map((m) => m.kind),
    ['submitted', 'submitted'],
  );
});

test('before any team has a result no team is at the top or named by rank', () => {
  const pending: BoardCell = { status: 'pending', pending: 1 };
  const board = boardOf([
    row(1, 1, 0, [pending, untried, untried]),
    row(2, 1, 0, [{ status: 'rejected', rejected: 3 }, untried, untried]),
  ]);
  const found = manyTries(board);
  assert.equal(found[0]?.team?.rank, undefined);
  assert.equal(found[0]?.weight, 40 + 3);
});
