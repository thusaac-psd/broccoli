import assert from 'node:assert/strict';
import { test } from 'node:test';

import type { BoardCell, BoardFeed, BoardRow } from '../feed/types.ts';
import { contextOf } from './context.ts';
import type { Reason, Suggestion } from './suggestions.ts';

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

function boardOf(rows: BoardRow[]): BoardFeed {
  return {
    held_back: false,
    full: true,
    problems: ['A', 'B', 'C'].map((label, j) => ({ id: 100 + j, label })),
    rows,
  };
}

const suggestion = (reason: Reason): Suggestion => ({
  id: 'x',
  shot: { scene: 'board', params: {} },
  reason,
  stakes: 'normal',
  expires_at_seconds: 0,
});

test('a suggestion’s facts: its team’s place, the gap above and how its problem goes', () => {
  const rejected: BoardCell = { status: 'rejected', rejected: 2 };
  const board = boardOf([
    row(1, 1, 2, [solved, solved, untried], { penalty_minutes: 90 }),
    row(2, 2, 1, [solved, rejected, untried], { penalty_minutes: 30 }),
    row(3, 3, 1, [solved, untried, untried], { penalty_minutes: 40 }),
  ]);
  const tries = suggestion({
    key: 'many-tries',
    team: 3,
    problem: 'B',
    tries: 5,
  });
  assert.deepEqual(contextOf(tries, board), {
    rank: 3,
    above: { name: 'Team 2', gap: { by: 'minutes', count: 10 } },
    problem: { label: 'B', solved: 1, tried: 2, scored: false },
  });
  // The leader has no one above; a reason with no problem names none.
  assert.deepEqual(
    contextOf(suggestion({ key: 'new-leader', team: 1 }), board),
    {
      rank: 1,
    },
  );
  assert.deepEqual(
    contextOf(suggestion({ key: 'freeze-soon', minutes: 5 }), board),
    {},
  );
  // Without a board, nothing.
  assert.deepEqual(contextOf(tries, null), {});
});

test('on a scored board the facts are in points', () => {
  const board: BoardFeed = {
    held_back: false,
    full: true,
    problems: [{ id: 1, label: 'A', max_score: 100 }],
    rows: [
      row(1, 1, 0, [{ status: 'solved', score: 100 }], { score: 300 }),
      row(2, 2, 0, [{ status: 'partial', score: 40 }], { score: 240 }),
    ],
  };
  const tries = suggestion({
    key: 'many-tries',
    team: 2,
    problem: 'A',
    tries: 5,
  });
  assert.deepEqual(contextOf(tries, board), {
    rank: 2,
    above: { name: 'Team 1', gap: { by: 'points', count: 60 } },
    problem: { label: 'A', solved: 1, tried: 2, scored: true },
  });
});

test('a disqualified team counts nowhere: not above, not on a problem', () => {
  const board = boardOf([
    row(1, 1, 2, [solved, solved, untried], { disqualified: true }),
    row(2, 1, 1, [solved, untried, untried], { penalty_minutes: 30 }),
  ]);
  assert.deepEqual(
    contextOf(suggestion({ key: 'new-leader', team: 2 }), board),
    {
      rank: 1,
    },
  );
  assert.deepEqual(
    contextOf(
      suggestion({ key: 'solve', team: 2, problem: 'B', misses: 0 }),
      board,
    ).problem,
    { label: 'B', solved: 0, tried: 0, scored: false },
  );
});
